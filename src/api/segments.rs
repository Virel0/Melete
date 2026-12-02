//! A file's intro, credits, recap and preview, for a Skip button, and the player saying an
//! intro or credits played through. Only chapters name a preview; a recap is named by one or
//! found by listening.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_playback};
use super::{ApiError, bad_request};
use crate::probe::{Chapter, chapters_of, named_recap_and_preview, named_segments};
use crate::segments::{self, Found, Segment, themes};

/// The intro and credits routes, for everyone signed in; an API key for playback may say one
/// was seen, as it reports progress.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/files/{id}/segments", get(file_segments))
        .route("/api/v1/files/{id}/segments/seen", put(seen))
        .route_layer(middleware::from_fn_with_state(auth, require_playback))
        .with_state(pool)
}

/// A segment as the API gives it, saying how it was found (`source`) and whether it's an
/// opening or ending new to the user (`new`).
fn segment(found: Option<(Segment, Found)>, new: bool) -> Value {
    found.map_or(Value::Null, |(s, how)| {
        let source = match how {
            Found::Audio => "audio",
            Found::Ending => "ending",
        };
        json!({ "start_seconds": s.start, "end_seconds": s.end, "source": source, "new": new })
    })
}

/// The file's intro and credits, each null when none was found; `scanned` says whether its
/// current version has been looked at yet.
async fn file_segments(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    super::playback::require_file(&pool, &current.access, id).await?;
    Ok(Json(of_file(&pool, id, current.user.id).await?))
}

/// Which part played through.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    kind: String,
}

/// Notes that the user played the file's intro or credits through, so a player may skip that
/// opening or ending by itself from now on, in every episode it's in.
async fn seen(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<Seen>,
) -> Result<StatusCode, ApiError> {
    if !matches!(body.kind.as_str(), "intro" | "credits") {
        return Err(bad_request("kind must be intro or credits"));
    }
    super::playback::require_file(&pool, &current.access, id).await?;
    themes::seen(&pool, id, current.user.id, &body.kind).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A segment from a chapter the file's author named, which says so (`source`); `new` as for
/// the one listening found, the same part of the file.
fn from_chapter(chapter: &Chapter, new: bool) -> Value {
    json!({ "start_seconds": chapter.start, "end_seconds": chapter.end, "source": "chapter",
            "new": new })
}

/// A recap or preview from a chapter: never told apart, so never new.
fn named(chapter: Option<&Chapter>) -> Value {
    chapter.map_or(
        Value::Null,
        |c| json!({ "start_seconds": c.start, "end_seconds": c.end, "source": "chapter" }),
    )
}

/// A file's intro and credits as the API gives them to a user, each saying how it was found
/// and whether it's new to them; file info and play answers carry it too. Chapters named as an
/// intro or credits come ahead of what listening found: the file's author marked them.
pub(super) async fn of_file(pool: &SqlitePool, id: i64, user_id: i64) -> Result<Value, ApiError> {
    of_file_as(pool, id, Some(user_id)).await
}

/// [`of_file`] for a user, or for a watch party guest (`None`): a guest has no history, so no
/// opening or ending is new to them, and a player skips none by itself.
pub(super) async fn of_file_as(
    pool: &SqlitePool,
    id: i64,
    user_id: Option<i64>,
) -> Result<Value, ApiError> {
    let found = segments::sourced(pool, id).await?;
    let (intro, credits) = found.unwrap_or((None, None));
    let intro = intro.map(|s| (s, Found::Audio));
    let (new_intro, new_credits) = match user_id {
        Some(user_id) => themes::new_to(pool, id, user_id).await?,
        None => (false, false),
    };
    let chapters = chapters_of(pool, id).await?;
    let (intro_chapter, credits_chapter) = named_segments(&chapters);
    // Only chapters name a preview; a recap a chapter names comes ahead of one listening
    // found, which never overlaps the intro served.
    let (recap, preview) = named_recap_and_preview(&chapters);
    let recap = match recap {
        Some(chapter) => named(Some(chapter)),
        None => heard_recap(pool, id, intro_chapter, intro).await?,
    };
    Ok(json!({
        "scanned": found.is_some(),
        "intro": intro_chapter
            .map_or_else(|| segment(intro, new_intro), |c| from_chapter(c, new_intro)),
        "credits": credits_chapter
            .map_or_else(|| segment(credits, new_credits), |c| from_chapter(c, new_credits)),
        "recap": recap,
        "preview": named(preview),
    }))
}

/// The recap listening found in a file, kept apart from the intro served (a chapter's, else
/// the one listening found); null when there's none.
async fn heard_recap(
    pool: &SqlitePool,
    id: i64,
    intro_chapter: Option<&Chapter>,
    intro: Option<(Segment, Found)>,
) -> Result<Value, ApiError> {
    let intro = intro_chapter
        .map(|c| Segment {
            start: c.start,
            end: c.end,
        })
        .or(intro.map(|(s, _)| s));
    let found = segments::recaps::of_file(pool, id).await?;
    Ok(found
        .and_then(|r| segments::recaps::apart(r, intro))
        .map_or(
            Value::Null,
            |r| json!({ "start_seconds": r.start, "end_seconds": r.end, "source": "audio" }),
        ))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::db;

    #[tokio::test]
    async fn segments_of_the_files_current_version_only() {
        let pool = db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Show', 'Show', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
                 season, episode, first_seen_generation, seen_generation, missing_since) VALUES
                 (1, 1, 'S01E01.mkv', 10, 1, 1, 1, 1, 1, 1, NULL),
                 (2, 1, 'S01E02.mkv', 10, 1, 1, 1, 2, 1, 1, NULL),
                 (3, 1, 'S01E03.mkv', 10, 1, 1, 1, 3, 1, 1, 5);
             INSERT INTO media_segment_scans (file_id, size, modified_at, scanned_at)
                 VALUES (1, 10, 1, 0);
             INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds)
                 VALUES (1, 'intro', 20.5, 110.0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let user = crate::auth::testing::user(&pool, "viewer", false).await;
        let (_, token) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap();
        let app = routes(pool.clone());
        let get = |uri: &str, token: Option<&str>| {
            let mut request = Request::get(uri);
            if let Some(token) = token {
                request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
            }
            let request = request.body(Body::empty()).unwrap();
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = response.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
                )
            }
        };
        assert_eq!(
            get("/api/v1/files/1/segments", Some(&token)).await,
            (
                StatusCode::OK,
                json!({
                    "scanned": true,
                    "intro": { "start_seconds": 20.5, "end_seconds": 110.0, "source": "audio",
                               "new": false },
                    "credits": null,
                    "recap": null,
                    "preview": null,
                })
            )
        );
        assert_eq!(
            get("/api/v1/files/2/segments", Some(&token)).await.1,
            json!({ "scanned": false, "intro": null, "credits": null, "recap": null,
                    "preview": null })
        );
        sqlx::query("UPDATE media_files SET size = 11 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            get("/api/v1/files/1/segments", Some(&token)).await.1,
            json!({ "scanned": false, "intro": null, "credits": null, "recap": null,
                    "preview": null }),
            "found in a version that's gone"
        );
        for uri in ["/api/v1/files/3/segments", "/api/v1/files/9/segments"] {
            assert_eq!(
                get(uri, Some(&token)).await.0,
                StatusCode::NOT_FOUND,
                "{uri}"
            );
        }
        assert_eq!(
            get("/api/v1/files/1/segments", None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn named_chapters_come_ahead_of_what_listening_found() {
        let pool = db::open_in_memory().await;
        let chapters = r#"[{"start_seconds": 0.0, "end_seconds": 30.0, "title": "Recap"},
            {"start_seconds": 30.0, "end_seconds": 120.0, "title": "OP"},
            {"start_seconds": 120.0, "end_seconds": 1300.0, "title": "Part A"},
            {"start_seconds": 1300.0, "end_seconds": 1390.0, "title": "ED"}]"#;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Show', 'Show', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
                 season, episode, first_seen_generation, seen_generation) VALUES
                 (1, 1, 'S01E01.mkv', 10, 1, 1, 1, 1, 1, 1),
                 (2, 1, 'S01E02.mkv', 10, 1, 1, 1, 2, 1, 1);
             INSERT INTO media_segment_scans (file_id, size, modified_at, scanned_at)
                 VALUES (1, 10, 1, 0);
             INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds)
                 VALUES (1, 'intro', 31.5, 118.0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        for file in [1, 2] {
            sqlx::query(
                "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info, chapters)
                 VALUES (?, 10, 1, 0, '{}', ?)",
            )
            .bind(file)
            .bind(chapters)
            .execute(&pool)
            .await
            .unwrap();
        }
        let intro = json!({ "start_seconds": 30.0, "end_seconds": 120.0, "source": "chapter",
                            "new": false });
        let credits = json!({ "start_seconds": 1300.0, "end_seconds": 1390.0, "source": "chapter", "new": false });
        let recap = json!({ "start_seconds": 0.0, "end_seconds": 30.0, "source": "chapter" });
        assert_eq!(
            of_file(&pool, 1, 1).await.ok().unwrap(),
            json!({ "scanned": true, "intro": intro, "credits": credits, "recap": recap,
                    "preview": null })
        );
        assert_eq!(
            of_file(&pool, 2, 1).await.ok().unwrap(),
            json!({ "scanned": false, "intro": intro, "credits": credits, "recap": recap,
                    "preview": null }),
            "reading chapters needs no listening"
        );
        // Chapters of a version that's gone don't count.
        sqlx::query("UPDATE media_files SET size = 11 WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            of_file(&pool, 2, 1).await.ok().unwrap(),
            json!({ "scanned": false, "intro": null, "credits": null, "recap": null,
                    "preview": null })
        );
    }

    #[tokio::test]
    async fn every_segment_says_how_it_was_found() {
        let pool = db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Film', 'Film', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 first_seen_generation, seen_generation) VALUES (1, 1, 'Film.mkv', 10, 1, 1, 1, 1);
             INSERT INTO media_credit_scans (file_id, size, modified_at, scanned_at,
                 start_seconds, end_seconds) VALUES (1, 10, 1, 0, 5400.0, 5600.0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            of_file(&pool, 1, 1).await.ok().unwrap(),
            json!({ "scanned": true, "intro": null, "credits":
                { "start_seconds": 5400.0, "end_seconds": 5600.0, "source": "ending",
                  "new": false },
                "recap": null, "preview": null })
        );
    }

    #[tokio::test]
    async fn an_opening_is_new_to_each_user_until_they_have_played_it_through() {
        let pool = db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Show', 'Show', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
                 season, episode, first_seen_generation, seen_generation) VALUES
                 (1, 1, 'S01E01.mkv', 10, 1, 1, 1, 1, 1, 1),
                 (2, 1, 'S02E01.mkv', 10, 1, 1, 2, 1, 1, 1),
                 (3, 1, 'S01E02.mkv', 10, 1, 1, 1, 2, 1, 1);
             INSERT INTO segment_themes (id, series_id, kind, fingerprint, created_at) VALUES
                 (7, 1, 'intro', x'01020304', 0), (8, 1, 'credits', x'01020304', 0);
             INSERT INTO media_segment_scans (file_id, size, modified_at, scanned_at)
                 VALUES (1, 10, 1, 0), (2, 10, 1, 0), (3, 10, 1, 0);
             INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds, theme_id)
                 VALUES (1, 'intro', 20.0, 110.0, 7), (1, 'credits', 1300.0, 1390.0, 8),
                     (2, 'intro', 5.0, 95.0, 7), (3, 'intro', 20.0, 110.0, NULL);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let mut tokens = Vec::new();
        for name in ["alice", "sam"] {
            let user = crate::auth::testing::user(&pool, name, false).await;
            let (_, token) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
                .await
                .unwrap();
            tokens.push(token);
        }
        let app = routes(pool.clone());
        let send = |method: &str, uri: &str, token: &str, body: Option<Value>| {
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap();
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = response.into_body().collect().await.unwrap().to_bytes();
                let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
                (status, body)
            }
        };
        let new = |file: i64, token: &str| {
            let uri = format!("/api/v1/files/{file}/segments");
            let token = token.to_owned();
            let send = &send;
            async move {
                let (_, body) = send("GET", &uri, &token, None).await;
                (body["intro"]["new"].clone(), body["credits"]["new"].clone())
            }
        };
        let (alice, sam) = (tokens[0].as_str(), tokens[1].as_str());
        assert_eq!(new(1, alice).await, (json!(true), json!(true)));
        assert_eq!(
            new(3, alice).await.0,
            json!(false),
            "found before: never new"
        );
        let seen = |file: i64, kind: &str, token: &str| {
            let uri = format!("/api/v1/files/{file}/segments/seen");
            send("PUT", &uri, token, Some(json!({ "kind": kind })))
        };
        assert_eq!(seen(1, "intro", alice).await.0, StatusCode::NO_CONTENT);
        assert_eq!(new(1, alice).await, (json!(false), json!(true)));
        assert_eq!(
            new(2, alice).await.0,
            json!(false),
            "the same opening in the next season"
        );
        assert_eq!(new(2, sam).await.0, json!(true), "each user their own");
        assert_eq!(seen(1, "intro", alice).await.0, StatusCode::NO_CONTENT);
        assert_eq!(seen(3, "intro", alice).await.0, StatusCode::NO_CONTENT);
        assert_eq!(seen(1, "credits", sam).await.0, StatusCode::NO_CONTENT);
        assert_eq!(new(1, sam).await, (json!(true), json!(false)));
        assert_eq!(
            seen(1, "recap", sam).await.0,
            StatusCode::BAD_REQUEST,
            "only intros and credits are told apart"
        );
        assert_eq!(seen(9, "intro", sam).await.0, StatusCode::NOT_FOUND);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM segment_themes_seen")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
    }

    #[tokio::test]
    async fn a_recap_listening_found_is_served_apart_from_the_intro() {
        let pool = db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 1, 'Show', 'Show', 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
                 season, episode, first_seen_generation, seen_generation) VALUES
                 (1, 1, 'S01E01.mkv', 10, 1, 1, 1, 1, 1, 1),
                 (2, 1, 'S01E02.mkv', 10, 1, 1, 1, 2, 1, 1);
             INSERT INTO media_segment_scans (file_id, size, modified_at, scanned_at)
                 VALUES (1, 10, 1, 0), (2, 10, 1, 0);
             INSERT INTO media_recap_scans (file_id, size, modified_at, scanned_at, version,
                 intro_end) VALUES (1, 10, 1, 0, 1, 90.0), (2, 10, 1, 0, 1, 90.0);
             INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds) VALUES
                 (1, 'intro', 40.0, 90.0), (1, 'recap', 0.0, 38.5),
                 (2, 'intro', 40.0, 90.0), (2, 'recap', 0.0, 38.5);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let recap = |file| {
            let pool = pool.clone();
            async move { of_file(&pool, file, 1).await.ok().unwrap()["recap"].clone() }
        };
        assert_eq!(
            recap(1).await,
            json!({ "start_seconds": 0.0, "end_seconds": 38.5, "source": "audio" })
        );
        // A chapter's intro, starting earlier than the one heard: the recap stops at it.
        let opening = r#"[{"start_seconds": 30.0, "end_seconds": 88.0, "title": "Opening"}]"#;
        sqlx::query(
            "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info, chapters)
             VALUES (2, 10, 1, 0, '{}', ?)",
        )
        .bind(opening)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            recap(2).await,
            json!({ "start_seconds": 0.0, "end_seconds": 30.0, "source": "audio" })
        );
        // A chapter named as the recap comes first.
        let named = r#"[{"start_seconds": 0.0, "end_seconds": 35.0, "title": "Previously"},
            {"start_seconds": 35.0, "end_seconds": 88.0, "title": "Opening"}]"#;
        sqlx::query("UPDATE media_probes SET chapters = ? WHERE file_id = 2")
            .bind(named)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            recap(2).await,
            json!({ "start_seconds": 0.0, "end_seconds": 35.0, "source": "chapter" })
        );
        // Found in a version of the file that's gone: none.
        sqlx::query("UPDATE media_files SET size = 11 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(recap(1).await, Value::Null);
    }
}
