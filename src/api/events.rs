//! Live updates for every app: one event stream per device, so an app learns
//! of a change as it happens instead of polling for it. Server-Sent Events, looked at every 2
//! seconds, each kind sent at the start and then whenever it changes:
//!
//! - `sync`: the newest change in the Aoide sync log the device would pull, `{"cursor": n}`;
//!   past its own cursor, it pulls now. Its own pushes aren't counted when it says which
//!   device it is (`?device=`), so a push isn't echoed back to the device that made it.
//! - `requests`: the user's newest requests with how each is getting on.
//! - `library`: how many movies, episodes, albums and tracks there are, with a version that
//!   changes whenever one is added or goes; Discover may then have changed too.
//! - `scan`: the scans running now in libraries the user may see, each with the folders it has
//!   read (written down once a second); sent once one runs, and as `[]` once none does.
//! - `favourites`: the version of the user's favourite movies and series, raised by each
//!   change, and how many there are, `{"version", "total"}`; sent once they've had any.
//! - `pins`: the user's pinned albums, artists and playlists, `{"version", "items"}`;
//!   sent once they've pinned anything.
//! - `household`: what everyone else who shares their listening is playing and played lately,
//!   as `GET /api/v1/music/household` lists `people`; sent once anyone else has chosen.
//! - `listening`: the listening-together sessions the device is in, each time one
//!   changes; sent once the device is in one, and as `[]` once it's in none again.
//! - `watch_party`: the watch parties the device is in, as `GET /api/v1/watch-parties` lists
//!   them, each time one changes; sent once the device is in one, and as `[]` once it's in none
//!   again.
//! - `translations`: the subtitle translations the user asked for that are waiting, with how far
//!   each has got, and once more each settled (`made` or `failed`) since the stream opened, as
//!   `GET /api/v1/files/{id}/subtitles/translations` gives them; sent once there's one, and as
//!   `[]` once there are none.
//! - `ai_device_changed`: `{"version"}`, which changes whenever what a device may keep for
//!   answering AI features itself does (`GET /api/v1/ai/device`): the models, the feature being
//!   turned off, or what the user may see; sent once devices may keep models, and on after it's
//!   turned off.
//! - `sign_in`: the devices waiting for the user to let them in, as
//!   `GET /api/v1/auth/quick-connect/waiting` lists them, for sessions and full API keys; sent
//!   once there's one, and as `[]` once there are none.
//!
//! Only what the way in opens is sent: no `sync` without music, and so on. The
//! stream ends when its session signs out and after 10 minutes; clients reconnect, and work
//! by polling when it's down.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router, middleware};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};
use crate::access::Access;
use crate::quick_connect::QuickConnect;
use crate::ways_in::{Opens, Part};

/// The event stream, for everyone signed in, with no local AI models.
#[cfg(test)]
pub fn routes(pool: SqlitePool) -> Router {
    routes_with(
        pool,
        std::path::PathBuf::from("/path/to/no/models"),
        Arc::default(),
    )
}

/// What the stream looks at: the database, where the local AI's models are, and the devices
/// waiting to be signed in.
#[derive(Clone)]
struct Watched {
    pool: SqlitePool,
    models: Arc<std::path::PathBuf>,
    quick: Arc<QuickConnect>,
}

/// The event stream, for everyone signed in, the local AI's models being in `models` and Quick
/// Connect's codes in `quick`.
pub fn routes_with(
    pool: SqlitePool,
    models: std::path::PathBuf,
    quick: Arc<QuickConnect>,
) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/events", get(events))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(Watched {
            pool,
            models: Arc::new(models),
            quick,
        })
}

#[derive(Deserialize)]
struct EventsQuery {
    /// The Aoide device id the app syncs as, so its own pushes aren't announced to it.
    device: Option<String>,
    /// The kinds of request `requests` follows, as `GET /api/v1/requests` takes `kinds`; left
    /// out for the kinds there were before books.
    request_kinds: Option<String>,
}

/// The newest sync-log change `user_id` would pull, leaving out what `device` pushed.
pub async fn sync_cursor(
    pool: &SqlitePool,
    user_id: i64,
    device: Option<&str>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT coalesce(max(seq), 0) FROM aoide_ops
         WHERE NOT (user_id = ?1 AND device_id IS ?2) AND (
                 user_id = ?1
              OR playlist_id IN (SELECT playlist_id FROM aoide_playlist_owners WHERE owner_user_id = ?1)
              OR playlist_id IN (SELECT playlist_id FROM aoide_playlist_shares WHERE grantee_user_id = ?1))",
    )
    .bind(user_id)
    .bind(device)
    .fetch_one(pool)
    .await
}

/// What's in the library, as counts and a version that changes when anything comes or goes;
/// video and music only as the way in opens them.
#[cfg(test)]
pub async fn library(
    pool: &SqlitePool,
    video: bool,
    music: bool,
) -> sqlx::Result<serde_json::Value> {
    library_for(pool, &Access::everything(), video, music).await
}

/// [`library`], counting only what a user may see.
pub async fn library_for(
    pool: &SqlitePool,
    access: &Access,
    video: bool,
    music: bool,
) -> sqlx::Result<serde_json::Value> {
    let (movies, movie_max, episodes, episode_max, albums, album_max, tracks, track_max): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT
             (SELECT count(*) FROM movies x WHERE x.missing_since IS NULL AND {movie}),
             (SELECT coalesce(max(x.id), 0) FROM movies x WHERE {movie}),
             (SELECT count(*) FROM media_files x WHERE x.series_id IS NOT NULL
                 AND x.missing_since IS NULL AND {file}),
             (SELECT coalesce(max(x.id), 0) FROM media_files x WHERE x.series_id IS NOT NULL
                 AND {file}),
             (SELECT count(*) FROM music_albums x WHERE x.missing_since IS NULL AND {album}),
             (SELECT coalesce(max(x.id), 0) FROM music_albums x WHERE {album}),
             (SELECT count(*) FROM music_tracks x WHERE x.missing_since IS NULL AND {track}),
             (SELECT coalesce(max(x.id), 0) FROM music_tracks x WHERE {track})",
        movie = access.movie_sql("x"),
        file = access.file_sql("x"),
        album = access.library_sql("x.library_id"),
        track = access.library_sql("x.library_id"),
    )))
    .fetch_one(pool)
    .await?;
    let mut body = serde_json::Map::new();
    let mut version = Vec::new();
    if video {
        body.insert("movies".into(), json!(movies));
        body.insert("episodes".into(), json!(episodes));
        version.extend([movies, movie_max, episodes, episode_max]);
    }
    if music {
        body.insert("albums".into(), json!(albums));
        body.insert("tracks".into(), json!(tracks));
        version.extend([albums, album_max, tracks, track_max]);
    }
    let version: Vec<String> = version.iter().map(i64::to_string).collect();
    body.insert("version".into(), json!(version.join(".")));
    Ok(serde_json::Value::Object(body))
}

/// `ai_device_changed`, with music, once devices may keep the local AI's models in `models`
/// (`crate::local_ai::on_device`); `kept` says it was sent, so it goes on after they no longer
/// may.
async fn device_models(
    music: bool,
    pool: &SqlitePool,
    access: &Access,
    models: &std::path::Path,
    kept: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<Option<(&'static str, String)>> {
    if !music {
        return Ok(None);
    }
    let changed = crate::local_ai::on_device::event(pool, &access.key(), models, kept).await?;
    Ok(changed.map(|version| ("ai_device_changed", version)))
}

/// The scans running now in libraries the user may see, once one has run since the stream
/// opened (`scanned`), so a stream opened with none running sends nothing; `[]` after.
async fn scans(
    pool: &SqlitePool,
    access: &Access,
    (video, music): (bool, bool),
    scanned: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<Option<String>> {
    use std::sync::atomic::Ordering;
    let library_sql = access.library_sql("p.library_id");
    let running = crate::library::progress::running(pool, &library_sql, video, music).await?;
    if !running.is_empty() {
        scanned.store(true, Ordering::Relaxed);
    }
    Ok(match scanned.load(Ordering::Relaxed) {
        true => Some(serde_json::to_string(&running)?),
        false => None,
    })
}

/// Whether there are `any` now, or have been since the stream opened, which `seen` keeps.
fn ever(seen: &std::sync::atomic::AtomicBool, any: bool) -> bool {
    use std::sync::atomic::Ordering;
    if any {
        seen.store(true, Ordering::Relaxed);
    }
    seen.load(Ordering::Relaxed)
}

/// The devices waiting for the user, once one has since the stream opened (`waited`), for a
/// session or a full API key (`full`): their codes are nobody else's to see.
fn signing_in(
    quick: &QuickConnect,
    (user, full): (i64, bool),
    waited: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<Option<(&'static str, String)>> {
    if !full {
        return Ok(None);
    }
    let waiting = quick.waiting_for(user);
    Ok(match ever(waited, !waiting.is_empty()) {
        true => Some(("sign_in", serde_json::to_string(&waiting)?)),
        false => None,
    })
}

async fn events(
    State(Watched {
        pool,
        models,
        quick,
    }): State<Watched>,
    Extension(current): Extension<CurrentUser>,
    opens: Option<Extension<Opens>>,
    Query(query): Query<EventsQuery>,
) -> Result<Response, ApiError> {
    let device = query.device.filter(|d| !d.is_empty());
    if device.as_ref().is_some_and(|d| d.chars().count() > 256) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "device is at most 256 characters",
        ));
    }
    let request_kinds = super::requests::kinds_asked(query.request_kinds.as_deref())?;
    let opens = opens.map_or(Opens(None), |Extension(o)| o);
    let (music, video, requests) = (
        opens.has(Part::Music),
        opens.has(Part::Video),
        opens.has(Part::Requests),
    );
    let user = current.user.id;
    let token = current.token_id;
    let full = current.scope.reaches(crate::auth::Scope::Full);
    let access = current.access.clone();
    // Aoide's sync and what listeners share can't be narrowed to some music libraries.
    let shared_music = music && current.access.sees_all_music(&pool).await?;
    // Whether the device has been in a session, and whether a scan has run, since the stream
    // opened.
    let listened = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let scanned = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let translated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let opened = crate::db::unix_now();
    let kept_models = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // A watch party's changes are sent at once: a play set a moment ahead must reach every
    // device before it starts.
    let wake = video.then(crate::watch_party::changes);
    let stream = super::progress::stream_of(pool, &current, (false, wake), move |pool| {
        let device = device.clone();
        let access = access.clone();
        let listened = listened.clone();
        let watched = watched.clone();
        let scanned = scanned.clone();
        let translated = translated.clone();
        let (kept_models, models) = (kept_models.clone(), models.clone());
        let request_kinds = request_kinds.clone();
        let (quick, waited) = (quick.clone(), waited.clone());
        async move {
            let mut kinds = Vec::new();
            kinds.extend(signing_in(&quick, (user, full), &waited)?);
            if shared_music {
                let cursor = sync_cursor(&pool, user, device.as_deref()).await?;
                kinds.push(("sync", json!({ "cursor": cursor }).to_string()));
            }
            if requests {
                let items = super::requests::newest(&pool, user, request_kinds.as_deref()).await?;
                kinds.push(("requests", serde_json::to_string(&items)?));
            }
            if music || video {
                let counts = library_for(&pool, &access, video, music).await?;
                kinds.push(("library", counts.to_string()));
            }
            if (music || video)
                && let Some(scans) = scans(&pool, &access, (video, music), &scanned).await?
            {
                kinds.push(("scan", scans));
            }
            if video && let Some(favourites) = super::favourites::event(&pool, user).await? {
                kinds.push(("favourites", favourites));
            }
            if music && let Some(pins) = super::music_pins::event(&pool, user).await? {
                kinds.push(("pins", pins));
            }
            kinds.extend(device_models(music, &pool, &access, &models, &kept_models).await?);
            if shared_music
                && let Some(people) = super::music_household::snapshot(&pool, user).await?
            {
                kinds.push(("household", people.to_string()));
            }
            if shared_music {
                let sessions = crate::listen::for_device(&pool, token).await?;
                if ever(&listened, !sessions.is_empty()) {
                    kinds.push(("listening", serde_json::to_string(&sessions)?));
                }
            }
            if video
                && let Some(translations) =
                    super::subtitles::translate::event(&pool, (user, &access), opened, &translated)
                        .await?
            {
                kinds.push(("translations", translations));
            }
            if video {
                let parties = crate::watch_party::for_device(&pool, token).await?;
                if ever(&watched, !parties.is_empty()) {
                    kinds.push(("watch_party", serde_json::to_string(&parties)?));
                }
            }
            Ok(kinds)
        }
    });
    Ok(stream.into_response())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use serde_json::value::RawValue;
    use tower::ServiceExt;

    use super::*;
    use crate::aoide::sync;
    use crate::auth::{self, TokenKind};

    async fn user(pool: &SqlitePool, name: &str) -> (i64, String) {
        let user = crate::auth::testing::user(pool, name, false).await;
        let token = auth::issue_token(pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        (user.id, token)
    }

    async fn push(pool: &SqlitePool, user: i64, device: &str, op_id: &str, playlist: Option<&str>) {
        let op = match playlist {
            Some(p) => format!(
                r#"{{"opId":"{op_id}","entity":"playlist_items","entityId":"{op_id}","operation":"upsert","payload":{{"id":"{op_id}","playlistId":"{p}"}},"createdAt":1}}"#
            ),
            None => format!(
                r#"{{"opId":"{op_id}","entity":"likes","entityId":"{op_id}","operation":"upsert","payload":{{"id":"{op_id}"}},"createdAt":1}}"#
            ),
        };
        let op = sync::validate(&RawValue::from_string(op).unwrap()).unwrap();
        sync::push(pool, user, device, vec![op], 1).await.unwrap();
    }

    #[tokio::test]
    async fn a_devices_own_pushes_arent_announced_to_it() {
        let pool = crate::db::open_in_memory().await;
        let ((alice, _), (bob, _)) = (user(&pool, "alice").await, user(&pool, "bob").await);
        push(&pool, alice, "phone", "a1", None).await; // seq 1
        push(&pool, alice, "desk", "a2", None).await; // seq 2
        push(&pool, alice, "phone", "a3", None).await; // seq 3
        assert_eq!(sync_cursor(&pool, alice, None).await.unwrap(), 3);
        assert_eq!(sync_cursor(&pool, alice, Some("phone")).await.unwrap(), 2);
        assert_eq!(sync_cursor(&pool, alice, Some("desk")).await.unwrap(), 3);
        // Bob's own log is his; a playlist shared with him brings its changes.
        push(&pool, alice, "phone", "own", Some("p")).await; // seq 4
        assert_eq!(sync_cursor(&pool, bob, None).await.unwrap(), 0);
        crate::aoide::library::share(&pool, "p", bob, true, 1)
            .await
            .unwrap();
        assert_eq!(sync_cursor(&pool, bob, None).await.unwrap(), 4);
    }

    #[tokio::test]
    async fn the_library_version_changes_when_anything_comes_or_goes() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', '/m');
             INSERT INTO music_albums (id, library_id, key, title, artist_name, folder, seen_generation)
                 VALUES (1, 1, 'k1', 'One', 'Alder', 'a', 1);
             INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, album_id, tagged, title, genres)
                 VALUES (1, 1, 'a/1', 1, 1, 1, 1, 1, 1, 'A1', '[]'), (2, 1, 'a/2', 1, 1, 1, 1, 1, 1, 'A2', '[]');"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        let before = library(&pool, true, true).await.unwrap();
        assert_eq!(
            (&before["albums"], &before["tracks"], &before["movies"]),
            (&json!(1), &json!(2), &json!(0))
        );
        // One goes and another comes: the counts stay, the version doesn't.
        sqlx::raw_sql(
            "UPDATE music_tracks SET missing_since = 1 WHERE id = 2;
             INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, album_id, tagged, title, genres)
                 VALUES (3, 1, 'a/3', 1, 1, 1, 1, 1, 1, 'A3', '[]');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let after = library(&pool, true, true).await.unwrap();
        assert_eq!(after["tracks"], before["tracks"]);
        assert_ne!(after["version"], before["version"]);
        let music_only = library(&pool, false, true).await.unwrap();
        assert!(music_only.get("movies").is_none() && music_only.get("tracks").is_some());
    }

    /// The kinds of event a stream sends at once, and its body to read on from.
    async fn open(
        app: &Router,
        token: &str,
        uri: &str,
        opens: Option<Opens>,
    ) -> (Vec<String>, Body) {
        let mut request = Request::get(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        if let Some(opens) = opens {
            request.extensions_mut().insert(opens);
        }
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut body = keep_reading(response.into_body());
        let mut kinds = Vec::new();
        // Everything is sent at the start; then nothing until something changes.
        while let Ok(Some(Ok(frame))) =
            tokio::time::timeout(Duration::from_millis(500), body.frame()).await
        {
            if let Ok(data) = frame.into_data() {
                kinds.push(String::from_utf8(data.to_vec()).unwrap());
            }
        }
        (kinds, body)
    }

    /// The stream read on in the background as a client reads it, its events kept for the
    /// test in order. Left unread while the test makes its next request, a look the stream was
    /// in the middle of would keep the test database's one connection, and that request would
    /// wait for it until the pool gave up.
    fn keep_reading(mut body: Body) -> Body {
        let (sent, mut kept) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(Ok(frame)) = body.frame().await {
                if let Ok(data) = frame.into_data()
                    && sent.send(data).is_err()
                {
                    return;
                }
            }
        });
        Body::from_stream(futures_util::stream::poll_fn(move |cx| {
            kept.poll_recv(cx)
                .map(|data| data.map(Ok::<_, std::convert::Infallible>))
        }))
    }

    fn kind(event: &str) -> &str {
        event
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches("event: ")
    }

    #[tokio::test]
    async fn pins_are_sent_once_there_are_any_and_when_they_change() {
        let pool = crate::db::open_in_memory().await;
        let (alice, token) = user(&pool, "alice").await;
        sqlx::query(
            "INSERT INTO music_pin_lists (user_id, version, updated_at) VALUES (?, 1, 0);
             INSERT INTO music_pins (user_id, position, kind, item) VALUES (?, 0, 'album', '7')",
        )
        .bind(alice)
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
        let app = routes(pool.clone());
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        let pins = first.iter().find(|e| kind(e) == "pins").expect("pins sent");
        assert!(pins.contains(r#"{"id":"7","kind":"album"}"#), "{pins}");

        sqlx::query("UPDATE music_pin_lists SET version = 2; DELETE FROM music_pins")
            .execute(&pool)
            .await
            .unwrap();
        let next = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("the change was sent")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let next = String::from_utf8(next.to_vec()).unwrap();
        assert_eq!(kind(&next), "pins");
        assert!(next.contains(r#"{"items":[],"version":2}"#), "{next}");
        // Not without music.
        let (video, _) = open(
            &app,
            &token,
            "/api/v1/events",
            Some(Opens(Some(vec![Part::Video]))),
        )
        .await;
        assert!(video.iter().all(|e| kind(e) != "pins"));
    }

    #[tokio::test]
    async fn favourites_are_sent_once_there_have_been_any_and_only_with_video() {
        let pool = crate::db::open_in_memory().await;
        let (alice, token) = user(&pool, "alice").await;
        let app = routes(pool.clone());
        let (first, _) = open(&app, &token, "/api/v1/events", None).await;
        assert!(first.iter().all(|e| kind(e) != "favourites"));
        sqlx::query("INSERT INTO favourite_versions (user_id, version) VALUES (?, 4)")
            .bind(alice)
            .execute(&pool)
            .await
            .unwrap();
        let (sent, _) = open(&app, &token, "/api/v1/events", None).await;
        let favourites = sent.iter().find(|e| kind(e) == "favourites").unwrap();
        assert!(
            favourites.contains(r#"{"total":0,"version":4}"#),
            "{favourites}"
        );
        let music = Some(Opens(Some(vec![Part::Music])));
        let (music, _) = open(&app, &token, "/api/v1/events", music).await;
        assert!(music.iter().all(|e| kind(e) != "favourites"));
    }

    #[tokio::test]
    async fn the_household_is_sent_once_anyone_else_has_chosen_to_share() {
        let pool = crate::db::open_in_memory().await;
        let (_, token) = user(&pool, "alice").await;
        let (bob, _) = user(&pool, "bob").await;
        let app = routes(pool.clone());
        let (first, _) = open(&app, &token, "/api/v1/events", None).await;
        assert!(
            first.iter().all(|e| kind(e) != "household"),
            "nobody shares"
        );

        sqlx::query("INSERT INTO music_listening_sharing VALUES (?, 1, 0)")
            .bind(bob)
            .execute(&pool)
            .await
            .unwrap();
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        let household = first
            .iter()
            .find(|e| kind(e) == "household")
            .expect("household sent");
        assert!(household.contains(r#""user":"bob""#), "{household}");

        sqlx::query("UPDATE music_listening_sharing SET sharing = 0")
            .execute(&pool)
            .await
            .unwrap();
        let next = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("the change was sent")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let next = String::from_utf8(next.to_vec()).unwrap();
        assert_eq!(kind(&next), "household");
        assert!(next.contains("data: []"), "{next}");
    }

    #[tokio::test]
    async fn one_stream_tells_a_device_what_changed() {
        let pool = crate::db::open_in_memory().await;
        let (alice, token) = user(&pool, "alice").await;
        let app = routes(pool.clone());
        let (first, mut body) = open(&app, &token, "/api/v1/events?device=phone", None).await;
        let kinds: Vec<&str> = first.iter().map(|e| kind(e)).collect();
        assert_eq!(kinds, ["sync", "requests", "library"]);
        assert!(first[0].contains(r#"data: {"cursor":0}"#), "{}", first[0]);

        // Its own push isn't news to it; another device's is.
        push(&pool, alice, "phone", "mine", None).await;
        push(&pool, alice, "desk", "theirs", None).await;
        let next = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("the change was sent")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let next = String::from_utf8(next.to_vec()).unwrap();
        assert_eq!(kind(&next), "sync");
        assert!(next.contains(r#"{"cursor":2}"#), "{next}");

        // Through a way that opens only music, requests aren't sent, nor video counts.
        let (music, _) = open(
            &app,
            &token,
            "/api/v1/events",
            Some(Opens(Some(vec![Part::Music]))),
        )
        .await;
        let kinds: Vec<&str> = music.iter().map(|e| kind(e)).collect();
        assert_eq!(kinds, ["sync", "library"]);
        assert!(!music[1].contains("movies"));
        let (none, _) = open(&app, &token, "/api/v1/events", Some(Opens(Some(vec![])))).await;
        assert!(none.is_empty());
    }

    #[tokio::test]
    async fn book_requests_are_sent_only_to_a_device_that_asks_for_them() {
        let pool = crate::db::open_in_memory().await;
        let (alice, token) = user(&pool, "alice").await;
        sqlx::query(
            "INSERT INTO requests (user_id, kind, tmdb_id, title, author, state, created_at)
             VALUES (?1, 'movie', 603, 'The Matrix', NULL, 'requested', 0),
                    (?1, 'book', NULL, 'Piranesi', 'Susanna Clarke', 'requested', 1)",
        )
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
        let app = routes(pool.clone());
        let sent = |events: Vec<String>| -> Vec<String> {
            let requests = events.iter().find(|e| kind(e) == "requests").unwrap();
            let data = requests
                .lines()
                .nth(1)
                .unwrap()
                .trim_start_matches("data: ");
            let items: Vec<serde_json::Value> = serde_json::from_str(data).unwrap();
            items
                .iter()
                .map(|r| r["kind"].as_str().unwrap().to_owned())
                .collect()
        };
        let (old, _) = open(&app, &token, "/api/v1/events", None).await;
        assert_eq!(sent(old), ["movie"]);
        let uri = "/api/v1/events?request_kinds=book,movie";
        let (asked, _) = open(&app, &token, uri, None).await;
        assert_eq!(sent(asked), ["book", "movie"]);
        let request = Request::get("/api/v1/events?request_kinds=poem")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let status = app.clone().oneshot(request).await.unwrap().status();
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_scan_is_sent_while_it_runs_then_as_none() {
        let pool = crate::db::open_in_memory().await;
        let (_, token) = user(&pool, "alice").await;
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let app = routes(pool.clone());
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        assert!(first.iter().all(|e| kind(e) != "scan"), "none running");

        // Progress is this database's own, so another test's scan never shows here.
        sqlx::query(
            "INSERT INTO scan_progress (library_id, whole, folders_done, started_at, updated_at)
             VALUES (1, 1, 12, 5, 5)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let running = next_event(&mut body).await;
        assert_eq!(kind(&running), "scan");
        assert!(
            running.contains(
                r#"[{"library":"movies","kind":"movies","whole":true,"folders_done":12,"started_at":5}]"#
            ),
            "{running}"
        );
        sqlx::query("DELETE FROM scan_progress")
            .execute(&pool)
            .await
            .unwrap();
        let done = next_event(&mut body).await;
        assert_eq!(
            (kind(&done), done.lines().nth(1)),
            ("scan", Some("data: []"))
        );
        // Not through a way in that opens neither video nor music.
        sqlx::query(
            "INSERT INTO scan_progress (library_id, whole, folders_done, started_at, updated_at)
             VALUES (1, 1, 0, 5, 5)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let requests = Some(Opens(Some(vec![Part::Requests])));
        let (only_requests, _) = open(&app, &token, "/api/v1/events", requests).await;
        assert!(only_requests.iter().all(|e| kind(e) != "scan"));
    }

    async fn next_event(body: &mut Body) -> String {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("the change was sent")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        String::from_utf8(frame.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn a_device_hears_of_its_listening_sessions() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', '/m');
             INSERT INTO music_albums (id, library_id, key, title, artist_name, folder,
                 seen_generation) VALUES (1, 1, 'k', 'A', 'B', 'a', 1);
             INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, album_id, tagged, title, genres)
                 VALUES (1, 1, 'a/1', 1, 1, 1, 1, 1, 1, 'One', '[]');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (alice, token) = user(&pool, "alice").await;
        let token_id: i64 = sqlx::query_scalar("SELECT id FROM tokens WHERE user_id = ?")
            .bind(alice)
            .fetch_one(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        assert!(
            first.iter().all(|e| kind(e) != "listening"),
            "nothing until it's in a session"
        );
        let state = crate::listen::State {
            queue: vec![1],
            index: 0,
            position_ms: 0,
            playing: true,
        };
        let id = crate::listen::start(&pool, alice, token_id, &state)
            .await
            .unwrap()
            .unwrap();
        let started = next_event(&mut body).await;
        assert_eq!(kind(&started), "listening");
        assert!(started.contains(r#""queue":[1]"#), "{started}");
        crate::listen::leave(&pool, token_id, id).await.unwrap();
        let left = next_event(&mut body).await;
        assert_eq!(
            (kind(&left), left.lines().nth(1)),
            ("listening", Some("data: []"))
        );
    }

    #[tokio::test]
    async fn a_device_hears_of_its_watch_parties() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Film', 'Film', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 first_seen_generation, seen_generation) VALUES (1, 1, 'Film/f.mkv', 1, 0, 1, 1, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (alice, token) = user(&pool, "alice").await;
        let token_id: i64 = sqlx::query_scalar("SELECT id FROM tokens WHERE user_id = ?")
            .bind(alice)
            .fetch_one(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        assert!(
            first.iter().all(|e| kind(e) != "watch_party"),
            "nothing until it's in a party"
        );
        let state = crate::watch_party::State {
            file_id: 1,
            position_ms: 0,
            playing: true,
        };
        let id = crate::watch_party::start(&pool, (alice, token_id), &state, None)
            .await
            .unwrap()
            .unwrap();
        let started = next_event(&mut body).await;
        assert_eq!(kind(&started), "watch_party");
        assert!(started.contains(r#""file_id":1"#), "{started}");
        crate::watch_party::leave(&pool, token_id, id)
            .await
            .unwrap();
        let left = next_event(&mut body).await;
        assert_eq!(
            (kind(&left), left.lines().nth(1)),
            ("watch_party", Some("data: []"))
        );
    }

    #[tokio::test]
    async fn a_watch_party_change_is_sent_at_once_not_at_the_next_look() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Film', 'Film', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 first_seen_generation, seen_generation) VALUES (1, 1, 'Film/f.mkv', 1, 0, 1, 1, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (alice, token) = user(&pool, "alice").await;
        let token_id: i64 = sqlx::query_scalar("SELECT id FROM tokens WHERE user_id = ?")
            .bind(alice)
            .fetch_one(&pool)
            .await
            .unwrap();
        let paused = crate::watch_party::State {
            file_id: 1,
            position_ms: 0,
            playing: false,
        };
        let id = crate::watch_party::start(&pool, (alice, token_id), &paused, None)
            .await
            .unwrap()
            .unwrap();
        let app = routes(pool.clone()).merge(crate::api::watch_parties::routes(pool.clone()));
        let (first, mut body) = open(&app, &token, "/api/v1/events", None).await;
        assert!(first.iter().any(|e| kind(e) == "watch_party"));
        // Played through the API just after a look: the next look is over a second away.
        let asked = std::time::Instant::now();
        let play = Request::put(format!("/api/v1/watch-parties/{id}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"version":1,"file_id":1,"position_ms":0,"playing":true}"#,
            ))
            .unwrap();
        let answered = app.clone().oneshot(play).await.unwrap();
        assert_eq!(answered.status(), StatusCode::OK);
        let changed = next_event(&mut body).await;
        assert_eq!(kind(&changed), "watch_party");
        assert!(changed.contains(r#""playing":true"#), "{changed}");
        assert!(
            asked.elapsed() < Duration::from_millis(700),
            "sent {:?} after the change",
            asked.elapsed()
        );
    }

    #[tokio::test]
    async fn a_device_waiting_for_the_user_is_sent_then_none_and_only_with_a_full_token() {
        let pool = crate::db::open_in_memory().await;
        let (alice, token) = user(&pool, "alice").await;
        let (_, bobs) = user(&pool, "bob").await;
        let read = crate::auth::Scope::Read;
        let key = auth::issue_scoped(&pool, alice, TokenKind::ApiKey, "k", read).await;
        let key = key.unwrap().1;
        let quick = Arc::new(QuickConnect::default());
        let app = routes_with(pool.clone(), "/path/to/no/models".into(), quick.clone());
        let named = |events: &[String]| events.iter().any(|e| kind(e) == "sign_in");
        let (none, _) = open(&app, &token, "/api/v1/events", None).await;
        assert!(!named(&none));

        let started = quick.start("Phone", "192.168.1.20", true).unwrap().unwrap();
        quick.offer(&started.code, alice);
        for (who, told) in [(&token, true), (&bobs, false), (&key, false)] {
            let (sent, _) = open(&app, who, "/api/v1/events", None).await;
            assert_eq!(named(&sent), told);
        }
        let (_, mut body) = open(&app, &token, "/api/v1/events", None).await;
        quick.refuse(&started.code, alice).unwrap();
        let next = tokio::time::timeout(Duration::from_secs(10), body.frame()).await;
        let data = next.unwrap().unwrap().unwrap().into_data().unwrap();
        let said = String::from_utf8(data.to_vec()).unwrap();
        assert!(said.contains("sign_in") && said.contains("[]"), "{said}");
    }
}
