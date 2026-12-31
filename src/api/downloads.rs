//! Downloads (admins only): grabbing an accepted search result, taking a season's search as a
//! sync would (`season`), the list of downloads, trying a failed one again, and testing the
//! seedbox connection.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router, middleware};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::downloads::{self, Download, NotRemoved, NotRetried, Pipeline, Refused};
use crate::seedbox::TestReport;
use crate::upgrades::{self, Deletion, Emptied, Emptying, NotRestored, Trashed};

mod held;
mod season;
mod streaming;
mod whole_series;

#[derive(Clone)]
struct DownloadState {
    watch: Arc<streaming::Shelf>,
    pool: SqlitePool,
    pipeline: Option<Arc<Pipeline>>,
    /// For Soulseek results.
    slskd: Option<Arc<crate::slskd::Client>>,
}

/// What's being previewed or streamed, and the piece tables it's checked with, kept while the
/// API is set up afresh for another service's settings. New download settings start it over.
#[derive(Clone, Default)]
pub struct Watch(Arc<std::sync::Mutex<Option<Watched>>>);

struct Watched {
    settings: crate::config::Downloads,
    recent: Arc<crate::media_source::verified::Recent>,
    shelf: Arc<streaming::Shelf>,
}

impl Watch {
    /// Gives a client made with `settings` the piece tables of the one before it, when its
    /// settings were the same.
    pub(crate) fn carry_on(
        &self,
        settings: &crate::config::Downloads,
        client: &mut crate::deluge::Client,
    ) {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match kept.as_ref().filter(|k| k.settings == *settings) {
            Some(same) => client.recent = same.recent.clone(),
            None => {
                *kept = Some(Watched {
                    settings: settings.clone(),
                    recent: client.recent.clone(),
                    shelf: Arc::default(),
                });
            }
        }
    }

    /// Forgets it all: downloads were turned off.
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The selections that go with `pipeline`: those kept, or none yet.
    fn shelf(&self, pipeline: Option<&Arc<Pipeline>>) -> Arc<streaming::Shelf> {
        let kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.as_ref()
            .filter(|k| pipeline.is_some_and(|p| Arc::ptr_eq(&p.deluge.recent, &k.recent)))
            .map_or_else(Arc::default, |k| k.shelf.clone())
    }
}

/// [`routes_with`], keeping nothing from an API built before.
#[cfg(test)]
pub fn routes(
    pool: SqlitePool,
    pipeline: Option<Arc<Pipeline>>,
    slskd: Option<Arc<crate::slskd::Client>>,
) -> Router {
    routes_with(pool, pipeline, slskd, &Watch::default())
}

/// The download routes, for admins only. Without `pipeline` (downloads off) or `slskd` (no
/// Soulseek), the routes that need them refuse.
pub fn routes_with(
    pool: SqlitePool,
    pipeline: Option<Arc<Pipeline>>,
    slskd: Option<Arc<crate::slskd::Client>>,
    watch: &Watch,
) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/releases/{id}/grab", post(grab))
        .route("/api/v1/searches/{id}/take", post(season::take_season))
        .route(
            "/api/v1/releases/{id}/whole-series",
            get(whole_series::preview).post(whole_series::replace),
        )
        .route("/api/v1/downloads", get(list))
        .route(
            "/api/v1/releases/{id}/stream",
            post(streaming::watch_only::start),
        )
        .route("/api/v1/streams", get(streaming::watch_only::list))
        .route(
            "/api/v1/streams/{id}",
            get(streaming::watch_only::files).delete(streaming::watch_only::close),
        )
        .route("/api/v1/downloads/{id}/preview", post(streaming::prepare))
        .route("/api/v1/watch/{id}", get(streaming::play))
        .route("/api/v1/watch/{id}/health", get(streaming::events))
        .route("/api/v1/downloads/{id}", delete(remove))
        .route("/api/v1/downloads/{id}/retry", post(retry))
        .route(
            "/api/v1/downloads/{id}/import-anyway",
            post(held::import_anyway),
        )
        .route("/api/v1/downloads/{id}/wrong-book", post(held::wrong_book))
        .route("/api/v1/downloads/clear-failed", post(clear_failed))
        .route("/api/v1/seedbox/test", post(test_seedbox))
        .route("/api/v1/trash", get(trash).delete(empty_trash))
        .route("/api/v1/trash/empty", post(start_emptying))
        .route("/api/v1/trash/emptying", get(emptying))
        .route("/api/v1/trash/{id}", delete(delete_trashed))
        .route("/api/v1/trash/{id}/restore", post(restore))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        // Wrap the admin check too, including requests refused before a handler runs.
        .route_layer(middleware::map_response(private_response))
        .with_state(DownloadState {
            watch: watch.shelf(pipeline.as_ref()),
            pool,
            pipeline,
            slskd,
        })
}

async fn private_response(mut reply: axum::response::Response) -> axum::response::Response {
    use axum::http::{HeaderValue, header};

    let headers = reply.headers_mut();
    // Range replies already set no-store. Cover listings and errors without reading the body.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("private, no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    reply
}

async fn grab(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<Download>, ApiError> {
    let soulseek: bool =
        sqlx::query_scalar("SELECT soulseek IS NOT NULL FROM release_decisions WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?
            .unwrap_or(false);
    if soulseek {
        let Some(slskd) = state.slskd.as_deref() else {
            return Err(refused(Refused::Soulseek));
        };
        let grabbed = crate::soulseek_downloads::grab(&state.pool, slskd, id).await?;
        return grabbed.map(Json).map_err(refused);
    }
    let Some(pipeline) = state.pipeline.as_deref() else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "downloads are off; MELETE_DOWNLOADS=on with Deluge's URL and password turns them on",
        ));
    };
    downloads::grab(&state.pool, &pipeline.deluge, &pipeline.fetcher, id)
        .await?
        .map(Json)
        .map_err(refused)
}

fn refused(refused: Refused) -> ApiError {
    let status = match refused {
        Refused::NoRelease => StatusCode::NOT_FOUND,
        Refused::NotAccepted(_)
        | Refused::NoLink
        | Refused::Already(_)
        | Refused::FailedBefore(_)
        | Refused::Soulseek
        | Refused::Blocklisted
        | Refused::Reordered
        | Refused::NoRoom => StatusCode::CONFLICT,
        Refused::Fetch(_) | Refused::Deluge(_) | Refused::Slskd(_) => StatusCode::BAD_GATEWAY,
    };
    ApiError::new(status, refused.to_string())
}

async fn test_seedbox(State(state): State<DownloadState>) -> Result<Json<TestReport>, ApiError> {
    let Some(seedbox) = state.pipeline.as_deref().and_then(|p| p.seedbox.as_ref()) else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "the download server isn't set up; MELETE_DOWNLOADS=on with the MELETE_SEEDBOX_* settings sets it up",
        ));
    };
    let deluge_paths: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT save_path FROM downloads WHERE state = 'completed' AND save_path IS NOT NULL
         ORDER BY save_path",
    )
    .fetch_all(&state.pool)
    .await?;
    seedbox
        .test(&deluge_paths)
        .await
        .map(Json)
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err.to_string()))
}

#[derive(serde::Deserialize)]
struct RemoveOptions {
    /// Also remove the torrent from Deluge (what it downloaded stays on the seedbox).
    #[serde(default)]
    from_deluge: bool,
    /// Remove the torrent from Deluge and have Deluge delete what it downloaded on the
    /// seedbox, for good. Never anything in a library.
    #[serde(default)]
    delete_data: bool,
}

async fn remove(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
    Query(options): Query<RemoveOptions>,
) -> Result<StatusCode, ApiError> {
    let removed = match downloads::removable(&state.pool, id).await? {
        Ok(removed) => removed,
        Err(NotRemoved::NotFound) => {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "no such download"));
        }
        Err(NotRemoved::Busy(now)) => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                match now.as_str() {
                    "transferring" => {
                        "it's being copied home; remove it once that's done or failed"
                    }
                    "imported" => "it's in the library already",
                    _ => "a Soulseek download can be removed once it has failed",
                },
            ));
        }
    };
    // Deluge first: if it can't be told, nothing changes here, and the admin can try again.
    // Deleting the data is Deluge's own remove-with-data, on the seedbox only; nothing in a
    // library is touched, and one being copied home or imported was refused above.
    if options.from_deluge || options.delete_data {
        let Some(hash) = &removed.infohash else {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "it isn't a torrent, so Deluge doesn't have it",
            ));
        };
        let Some(pipeline) = &state.pipeline else {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "downloading is off, so Melete can't reach Deluge; remove it there yourself",
            ));
        };
        pipeline
            .deluge
            .remove(hash, options.delete_data)
            .await
            .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, format!("Deluge: {err}")))?;
    }
    if downloads::remove(&state.pool, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(
            StatusCode::CONFLICT,
            "it moved on while being removed; look again",
        ))
    }
}

/// Tries a failed download again: a torrent that finished on the seedbox, still in Deluge (or
/// removed there with its files kept), is handed back to the transfer, which brings it home
/// from the seedbox without downloading it again. One whose release is blocklisted (judged not
/// the title, or unsuitable) isn't.
async fn retry(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<Json<Download>, ApiError> {
    let retryable = match downloads::retryable(&state.pool, id).await? {
        Ok(retryable) => retryable,
        Err(NotRetried::NotFound) => {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "no such download"));
        }
        Err(not) => return Err(ApiError::new(StatusCode::CONFLICT, not.to_string())),
    };
    let Some(pipeline) = &state.pipeline else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "downloads are off, so nothing is copied home; MELETE_DOWNLOADS=on with Deluge's URL and password turns them on",
        ));
    };
    if retryable.in_deluge {
        let hashes = [retryable.infohash.clone()];
        let found = pipeline
            .deluge
            .statuses(&hashes)
            .await
            .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, format!("Deluge: {err}")))?;
        let Some(status) = found.get(&retryable.infohash) else {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "Deluge no longer has it, so what it downloaded may be gone from the download server; search again instead",
            ));
        };
        // Moved in Deluge since it failed, say: it's fetched from where it is now.
        downloads::found_again(&state.pool, id, status).await?;
    }
    if !downloads::retry(&state.pool, id).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "it moved on meanwhile; look again",
        ));
    }
    downloads::get(&state.pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such download"))
}

#[derive(serde::Serialize)]
struct Cleared {
    removed: u64,
}

#[derive(serde::Deserialize)]
struct ClearOptions {
    /// Only failed downloads for movies, series or music.
    #[serde(rename = "for")]
    only: Option<downloads::For>,
}

async fn clear_failed(
    State(state): State<DownloadState>,
    Query(options): Query<ClearOptions>,
) -> Result<Json<Cleared>, ApiError> {
    Ok(Json(Cleared {
        removed: downloads::clear_failed(&state.pool, options.only).await?,
    }))
}

/// An invitation to ask for the current choices. Listing stays local, including on refresh.
async fn list(
    State(state): State<DownloadState>,
    limit: Option<Extension<crate::ways_in::VideoLimit>>,
) -> Result<Json<Vec<Download>>, ApiError> {
    let client = state
        .pipeline
        .as_deref()
        .filter(|p| p.deluge.previews && p.seedbox.is_some())
        .filter(|_| limit.is_none_or(|Extension(l)| l.0.is_none()))
        .map(|p| &p.deluge);
    let mut rows = downloads::list(&state.pool).await?;
    #[cfg(all(feature = "pieria", target_os = "linux"))]
    if let Some(seed) = state.pipeline.as_ref().and_then(|p| p.seedbox.as_ref()) {
        seed.listening.attach(&mut rows);
    }
    for download in &mut rows {
        let (Some(client), Some(hash)) = (client, download.infohash.as_deref()) else {
            continue;
        };
        download.preview = download.source == "torrent"
            && (download.wanted_movie_id.is_some() || download.wanted_series_id.is_some())
            && match download.state.as_str() {
                "completed" | "transferring" => true,
                "downloading" => client.recent.get(download.id, hash).is_some(),
                _ => false,
            };
    }
    Ok(Json(rows))
}

async fn trash(State(state): State<DownloadState>) -> Result<Json<Vec<Trashed>>, ApiError> {
    Ok(Json(upgrades::list(&state.pool).await?))
}

/// Empties the trash now rather than after 30 days, answering once every file has been seen
/// to. The web starts [`start_emptying`] instead, which doesn't wait.
async fn empty_trash(State(state): State<DownloadState>) -> Result<Json<Emptied>, ApiError> {
    Ok(Json(
        upgrades::delete_now(&state.pool, None)
            .await?
            .unwrap_or_default(),
    ))
}

/// Starts emptying the trash in the background (unless it's under way); how it's going.
async fn start_emptying(
    State(state): State<DownloadState>,
) -> Result<(StatusCode, Json<Emptying>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(upgrades::start_emptying(&state.pool).await?),
    ))
}

/// How emptying the trash is going, or how it last went.
async fn emptying() -> Json<Emptying> {
    Json(upgrades::emptying())
}

/// Deletes one file from the trash now.
async fn delete_trashed(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    match upgrades::delete_one(&state.pool, id).await? {
        None => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such file in the trash",
        )),
        Some(Deletion::Gone) => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(Deletion::Waiting) => Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "message": "the delete is taking long and its library isn't responding; it's recorded once the delete finishes"
            })),
        )
            .into_response()),
        Some(Deletion::Left(why)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("it was left alone: {why}"),
        )),
    }
}

async fn restore(
    State(state): State<DownloadState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    match upgrades::restore(&state.pool, id).await? {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(NotRestored::NotInTrash) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such file in the trash",
        )),
        Err(NotRestored::Failed(why)) => Err(ApiError::new(StatusCode::CONFLICT, why)),
        Err(NotRestored::Waiting(_)) => Ok(StatusCode::ACCEPTED),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::header;
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::config::Secret;
    use crate::db;
    use crate::deluge::{self, testing};

    async fn send(app: &Router, method: &str, uri: &str, token: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn admin(pool: &SqlitePool) -> String {
        let user = crate::auth::testing::user(pool, "admin", true).await;
        auth::issue_token(pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1
    }

    #[tokio::test]
    async fn grabbing_needs_downloads_turned_on() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let app = routes(pool, None, None);
        let (status, body) = send(&app, "POST", "/api/v1/releases/1/grab", &token).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("MELETE_DOWNLOADS=on")
        );
        let (status, body) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!((status, body), (StatusCode::OK, serde_json::json!([])));
    }

    #[tokio::test]
    async fn a_soulseek_result_goes_to_slskd_even_with_deluge_off() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
                 VALUES (1, 'mb-a', 'Radiohead', 1, 'all', 'lidarr', 0);
             INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at)
                 VALUES (7, 1, 'rg', 'OK Computer', 1, 'lidarr', 0);
             INSERT INTO searches (id, wanted_album_id, searched_at, indexers) VALUES (1, 7, 0, '[]');
             INSERT INTO release_decisions (id, search_id, title, accepted, decision, soulseek)
                 VALUES (5, 1, 'Radiohead - OK Computer', 1, '{\"accepted\":true,\"reasons\":[]}',
                         '{\"username\":\"alice\",\"folder\":\"a\",\"files\":[{\"filename\":\"a\\\\01.flac\",\"size\":9}]}');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (slskd, seen) = crate::slskd::testing::start(serde_json::json!([]), 1).await;
        let app = routes(pool.clone(), None, Some(Arc::new(slskd)));
        let (status, body) = send(&app, "POST", "/api/v1/releases/5/grab", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["source"], "soulseek");
        assert_eq!(body["infohash"], serde_json::Value::Null);
        assert_eq!(seen.lock().unwrap().enqueued.len(), 1);
        let (status, body) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body[0]["source"], "soulseek");

        // Without slskd set up, it says so, rather than that Deluge is off.
        let app = routes(pool, None, None);
        let (status, body) = send(&app, "POST", "/api/v1/releases/5/grab", &token).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("slskd isn't set up"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn grabs_through_deluge_and_lists_the_download() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        // An indexer serving the test torrent.
        let feed = axum::Router::new().fallback(|| async {
            include_bytes!("../../tests/fixtures/deluge/movie.torrent").to_vec()
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = format!("http://{}/t", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, feed).await.unwrap() });
        sqlx::query("INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES (1, 1, 'M', 1, 'radarr', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO searches (id, wanted_movie_id, searched_at, indexers) VALUES (1, 1, 0, '[]')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO release_decisions (id, search_id, title, download_url, accepted, decision)
             VALUES (7, 1, 'Some.Movie.2024.1080p.WEB-DL.H264-GRP', ?, 1, '{\"accepted\":true,\"rejections\":[]}')",
        )
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
        let (url, _fake) = testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        });
        let app = routes(pool, Some(pipeline), None);
        let (status, download) = send(&app, "POST", "/api/v1/releases/7/grab", &token).await;
        assert_eq!(status, StatusCode::OK, "{download}");
        assert_eq!(download["state"], "downloading");
        let (status, again) = send(&app, "POST", "/api/v1/releases/7/grab", &token).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            again["error"],
            format!("it's already download {}", download["id"])
        );
        let (_, listed) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(listed, serde_json::json!([download]));
        let (status, _) = send(&app, "POST", "/api/v1/releases/99/grab", &token).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn removing_a_download_can_delete_its_data_on_the_seedbox_only() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let hash = |n: u8| format!("{:040x}", n);
        sqlx::query("INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES (1, 1, 'M', 1, 'manual', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let (url, fake) = testing::start().await;
        fake.lock().unwrap().connected = true;
        for (id, state) in [
            (1, "completed"),
            (2, "transferring"),
            (3, "imported"),
            (4, "downloading"),
        ] {
            sqlx::query(
                "INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, added_at, updated_at)
                 VALUES (?, ?, 'M.2024', 1, '{}', ?, 0, 0)",
            )
            .bind(id)
            .bind(hash(id))
            .bind(state)
            .execute(&pool)
            .await
            .unwrap();
            fake.lock()
                .unwrap()
                .torrents
                .insert(hash(id), testing::status("M", "Seeding", 100.0, true));
        }
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        });
        let app = routes(pool.clone(), Some(pipeline), None);

        // Being copied home, or in the library already: refused, and Deluge isn't asked.
        for id in [2, 3] {
            let (status, _) = send(
                &app,
                "DELETE",
                &format!("/api/v1/downloads/{id}?delete_data=true"),
                &token,
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{id}");
        }
        assert!(fake.lock().unwrap().data_removed.is_empty());
        assert_eq!(fake.lock().unwrap().torrents.len(), 4);

        // Removing it from Deluge alone keeps its data.
        let (status, _) = send(
            &app,
            "DELETE",
            "/api/v1/downloads/4?from_deluge=true",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(fake.lock().unwrap().data_removed.is_empty());

        // Finished on the seedbox and not yet copied home: Deluge deletes it with its data.
        let (status, body) = send(
            &app,
            "DELETE",
            "/api/v1/downloads/1?delete_data=true",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(fake.lock().unwrap().data_removed, [hash(1)]);
        assert!(!fake.lock().unwrap().torrents.contains_key(&hash(1)));
        let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM downloads ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(left, [2, 3]);
    }

    #[tokio::test]
    async fn removes_downloads_and_clears_failed_ones_but_never_mid_copy() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let hash = |n: u8| format!("{:040x}", n);
        sqlx::query("INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES (1, 1, 'M', 1, 'manual', 0)")
            .execute(&pool)
            .await
            .unwrap();
        for (id, state) in [
            (1, "downloading"),
            (2, "transferring"),
            (3, "failed"),
            (4, "failed"),
            (5, "imported"),
            (6, "downloading"),
        ] {
            sqlx::query(
                "INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, added_at, updated_at)
                 VALUES (?, ?, 'M.2024', 1, '{}', ?, 0, 0)",
            )
            .bind(id)
            .bind(hash(id))
            .bind(state)
            .execute(&pool)
            .await
            .unwrap();
        }
        let (url, fake) = testing::start().await;
        fake.lock().unwrap().connected = true;
        fake.lock()
            .unwrap()
            .torrents
            .insert(hash(1), testing::status("M", "Downloading", 10.0, false));
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        });
        let app = routes(pool.clone(), Some(pipeline), None);
        let ids = |listed: &Value| -> Vec<i64> {
            listed
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["id"].as_i64().unwrap())
                .collect()
        };

        // Downloading, and removed from Deluge too; what it downloaded stays on the seedbox.
        let (status, body) = send(
            &app,
            "DELETE",
            "/api/v1/downloads/1?from_deluge=true",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(fake.lock().unwrap().torrents.is_empty());
        assert!(
            fake.lock()
                .unwrap()
                .calls
                .contains(&"core.remove_torrent".to_owned())
        );
        // Deluge no longer having one isn't a failure.
        let (status, _) = send(
            &app,
            "DELETE",
            "/api/v1/downloads/6?from_deluge=true",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // Mid-copy and imported ones stay.
        for id in [2, 5] {
            let (status, _) =
                send(&app, "DELETE", &format!("/api/v1/downloads/{id}"), &token).await;
            assert_eq!(status, StatusCode::CONFLICT, "{id}");
        }
        let (status, _) = send(&app, "DELETE", "/api/v1/downloads/99", &token).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // A failed one on its own, then the rest of the failed ones at once.
        let (status, _) = send(&app, "DELETE", "/api/v1/downloads/3", &token).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // Only series' failed downloads: none of these.
        let (status, cleared) = send(
            &app,
            "POST",
            "/api/v1/downloads/clear-failed?for=series",
            &token,
        )
        .await;
        assert_eq!(
            (status, cleared),
            (StatusCode::OK, serde_json::json!({ "removed": 0 }))
        );
        let (status, cleared) = send(
            &app,
            "POST",
            "/api/v1/downloads/clear-failed?for=movies",
            &token,
        )
        .await;
        assert_eq!(
            (status, cleared),
            (StatusCode::OK, serde_json::json!({ "removed": 1 }))
        );
        let (_, listed) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(ids(&listed), [5, 2]);
        // The wanted title stays wanted.
        let wanted: i64 = sqlx::query_scalar("SELECT count(*) FROM wanted_movies")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(wanted, 1);

        // With downloading off, Deluge can't be asked, and nothing is removed.
        sqlx::query("UPDATE downloads SET state = 'failed' WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        let app = routes(pool, None, None);
        let (status, _) = send(
            &app,
            "DELETE",
            "/api/v1/downloads/2?from_deluge=true",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (_, listed) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(ids(&listed), [5, 2]);
    }

    #[tokio::test]
    async fn a_failed_torrent_still_on_the_seedbox_is_tried_again() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let hash = |n: u8| format!("{:040x}", n);
        sqlx::query("INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES (1, 1, 'M', 1, 'manual', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let (url, fake) = testing::start().await;
        fake.lock().unwrap().connected = true;
        // (id, state, title, finished, removed from Deluge, in Deluge)
        for (id, state, title, finished, removed, in_deluge) in [
            (1, "failed", "M.2024.A", true, None, true),
            (2, "imported", "M.2024.B", true, None, true),
            (3, "failed", "M.2024.C", true, None, true),
            (4, "failed", "M.2024.D", false, None, true),
            (5, "failed", "M.2024.E", true, None, false),
            (6, "failed", "M.2024.F", true, Some("with_data"), false),
            (7, "failed", "M.2024.G", true, Some("kept_data"), false),
        ] {
            sqlx::query(
                "INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, added_at,
                     updated_at, completed_at, deluge_removed, attempts, next_attempt_at, message)
                 VALUES (?, ?, ?, 1, '{}', ?, 0, 0, ?, ?, 11, 99, 'gave up after 12 tries')",
            )
            .bind(id)
            .bind(hash(id))
            .bind(title)
            .bind(state)
            .bind(finished.then_some(0))
            .bind(removed)
            .execute(&pool)
            .await
            .unwrap();
            if in_deluge {
                fake.lock()
                    .unwrap()
                    .torrents
                    .insert(hash(id), testing::status("M", "Seeding", 100.0, true));
            }
        }
        // Judged not the title: its release was blocklisted.
        crate::blocklist::add(&pool, crate::blocklist::From::Download(3))
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO downloads (id, source, soulseek, title, decision, state, added_at,
                 updated_at, completed_at)
             VALUES (8, 'soulseek', '{}', 'A - One', '{}', 'failed', 0, 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        });
        let app = routes(pool.clone(), Some(pipeline), None);
        let retry = |id: i64| format!("/api/v1/downloads/{id}/retry");

        // Not for a guest.
        let guest = crate::auth::testing::user(&pool, "alice", false).await;
        let guest = auth::issue_token(&pool, guest.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        assert_eq!(
            send(&app, "POST", &retry(1), &guest).await.0,
            StatusCode::FORBIDDEN
        );

        for (id, why) in [
            (2, "only a failed download"),
            (3, "its release is blocklisted"),
            (4, "never finished downloading"),
            (5, "Deluge no longer has it"),
            (6, "no longer on the download server"),
            (8, "only a torrent"),
        ] {
            let (status, body) = send(&app, "POST", &retry(id), &token).await;
            assert_eq!(status, StatusCode::CONFLICT, "{id}: {body}");
            assert!(
                body["error"].as_str().unwrap().contains(why),
                "{id}: {body}"
            );
        }
        assert_eq!(
            send(&app, "POST", &retry(99), &token).await.0,
            StatusCode::NOT_FOUND
        );
        // Downloads off: nothing would copy it home.
        let off = routes(pool.clone(), None, None);
        assert_eq!(
            send(&off, "POST", &retry(1), &token).await.0,
            StatusCode::CONFLICT
        );

        // In Deluge, or removed there with its files kept: handed back to the transfer.
        for id in [1, 7] {
            let (status, body) = send(&app, "POST", &retry(id), &token).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body}");
            assert_eq!(body["state"], "completed");
            assert_eq!(body["message"], downloads::TRYING_AGAIN);
        }
        let rows: Vec<(i64, String, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, state, attempts, next_attempt_at FROM downloads ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let state = |id: i64| rows.iter().find(|r| r.0 == id).unwrap().clone();
        assert_eq!(state(1), (1, "completed".into(), 0, None));
        assert_eq!(state(7), (7, "completed".into(), 0, None));
        for id in [3, 4, 5, 6, 8] {
            assert_eq!(state(id).1, "failed", "{id}");
        }
        // Once handed back, it isn't failed any more.
        let (status, _) = send(&app, "POST", &retry(1), &token).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[cfg(all(feature = "pieria", target_os = "linux"))]
    #[tokio::test]
    async fn listening_cues_are_only_on_the_admin_list_for_the_matching_import() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let viewer = auth::testing::user(&pool, "viewer", false).await;
        let other = auth::issue_token(&pool, viewer.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        sqlx::query(
            "INSERT INTO downloads (id, infohash, title, decision, state, added_at, updated_at)
             VALUES (1,lower(hex(randomblob(20))), 'A','{}','imported',8,9),
                    (2,lower(hex(randomblob(20))), 'B','{}','failed',8,9),
                    (3,lower(hex(randomblob(20))), 'C','{}','imported',9,9)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (url, _fake) = testing::start().await;
        let seedbox = crate::seedbox::Seedbox::new(crate::config::Seedbox {
            host: "127.0.0.1".into(),
            port: 22,
            user: "test".into(),
            password: Secret::for_tests("pw"),
            host_key: "unused".into(),
            deluge_dir: "/Completed".into(),
            sftp_dir: "/Completed".into(),
        });
        for id in 1..=3 {
            seedbox.listening.record(id, 8, Some("sample cue".into()));
        }
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: Some(seedbox),
        });
        let app = routes(pool.clone(), Some(pipeline), None);
        let (status, denied) = send(&app, "GET", "/api/v1/downloads", &other).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(!denied.to_string().contains("sample cue"));
        let (status, listed) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(status, StatusCode::OK);
        let rows = listed.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for row in rows {
            if row["id"] == 1 {
                assert_eq!(row["audio_cue"], "sample cue");
            } else {
                assert_eq!(row.get("audio_cue"), Some(&Value::Null));
            }
        }
        let ordinary = serde_json::to_value(downloads::list(&pool).await.unwrap()).unwrap();
        for row in ordinary.as_array().unwrap() {
            assert_eq!(row.get("audio_cue"), Some(&Value::Null));
        }
    }

    #[tokio::test]
    async fn tests_the_seedbox_and_its_folders() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let (status, body) = send(
            &routes(pool.clone(), None, None),
            "POST",
            "/api/v1/seedbox/test",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(body["error"].as_str().unwrap().contains("MELETE_SEEDBOX_"));

        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("Completed")).unwrap();
        let server = crate::seedbox::testing::start(root.path()).await;
        sqlx::query(
            "INSERT INTO downloads (infohash, title, decision, state, save_path, added_at, updated_at)
             VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'M', '{}', 'completed', '/home/user/Completed', 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (url, _fake) = testing::start().await;
        let pipeline = Arc::new(Pipeline {
            deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: Some(crate::seedbox::Seedbox::new(crate::config::Seedbox {
                host: "127.0.0.1".into(),
                port: server.port,
                user: "user".into(),
                password: Secret::for_tests("pw"),
                host_key: server.fingerprint.clone(),
                deluge_dir: "/home/user/Completed".into(),
                sftp_dir: "/Completed".into(),
            })),
        });
        let (status, report) = send(
            &routes(pool, Some(pipeline), None),
            "POST",
            "/api/v1/seedbox/test",
            &token,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{report}");
        assert_eq!(
            report,
            serde_json::json!({ "host_key": server.fingerprint, "folder": "/Completed", "entries": 0,
                                "completed": [{ "deluge_path": "/home/user/Completed", "sftp_path": "/Completed", "found": true }] })
        );
    }

    /// A download held because its files said it's another book: Dune wanted, and download 1
    /// of it held.
    async fn held_download(pool: &SqlitePool) {
        sqlx::raw_sql(
            "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
                 VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 1, 0);
             INSERT INTO downloads (id, infohash, title, wanted_book_id, decision, state, added_at,
                 updated_at, attempts, held)
             VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Frank Herbert - Dune EPUB', 4,
                 '{}', 'completed', 0, 0, 3, 'it says it''s \"Children of Dune\" by Frank Herbert');
             INSERT INTO downloads (id, infohash, title, decision, state, added_at, updated_at)
             VALUES (2, 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'Some.Movie', '{}', 'completed',
                 0, 0);",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn import_anyway_lets_a_held_book_come_home_unchecked() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        held_download(&pool).await;
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(status, StatusCode::OK);
        let listed = |id: i64| {
            body.as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"] == id)
                .unwrap()
        };
        assert_eq!(
            listed(1)["held"],
            "it says it's \"Children of Dune\" by Frank Herbert"
        );
        assert_eq!(listed(2)["held"], Value::Null);
        let (status, body) = send(&app, "POST", "/api/v1/downloads/1/import-anyway", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["held"], Value::Null);
        assert_eq!(body["state"], "completed");
        let row: (bool, i64) =
            sqlx::query_as("SELECT import_anyway, attempts FROM downloads WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row, (true, 0));

        // Nothing to choose once it isn't held, or for one never held, or none at all.
        for (uri, want) in [
            ("/api/v1/downloads/1/import-anyway", StatusCode::CONFLICT),
            ("/api/v1/downloads/2/import-anyway", StatusCode::CONFLICT),
            ("/api/v1/downloads/2/wrong-book", StatusCode::CONFLICT),
            ("/api/v1/downloads/9/wrong-book", StatusCode::NOT_FOUND),
        ] {
            let (status, body) = send(&app, "POST", uri, &token).await;
            assert_eq!(status, want, "{uri}: {body}");
        }
        let two: (String, i64) =
            sqlx::query_as("SELECT state, import_anyway FROM downloads WHERE id = 2")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(two, ("completed".to_owned(), 0));
    }

    #[tokio::test]
    async fn wrong_book_blocklists_and_fails_a_held_book() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        held_download(&pool).await;
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "POST", "/api/v1/downloads/1/wrong-book", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "failed");
        assert_eq!(body["held"], Value::Null);
        let listed: Vec<String> = sqlx::query_scalar("SELECT title FROM blocklist")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(listed, ["Frank Herbert - Dune EPUB"]);
        let (status, _) = send(&app, "POST", "/api/v1/downloads/1/wrong-book", &token).await;
        assert_eq!(status, StatusCode::CONFLICT, "chosen once only");
    }

    /// Download 3 of a wanted movie nobody watches for any more, held because of what's in it.
    async fn held_film(pool: &SqlitePool) {
        sqlx::raw_sql(
            "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at)
                 VALUES (1, 1, 'Dune', 0, 'manual', 0);
             INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, added_at,
                 updated_at, held)
             VALUES (3, 'cccccccccccccccccccccccccccccccccccccccc', 'Dune.2021', 1, '{}',
                 'completed', 0, 0, 'Dune.mkv is a program, not a video');",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_held_film_is_let_in_or_blocked() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        held_film(&pool).await;
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "POST", "/api/v1/downloads/3/import-anyway", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["held"], Value::Null);
        assert_eq!(
            body["message"],
            "an admin said to import it anyway, whatever it holds"
        );
        let (status, _) = send(&app, "POST", "/api/v1/downloads/3/wrong-book", &token).await;
        assert_eq!(status, StatusCode::CONFLICT, "chosen once only");

        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        held_film(&pool).await;
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "POST", "/api/v1/downloads/3/wrong-book", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "failed");
        let blocked = "an admin blocked it; the release is blocklisted";
        assert!(body["message"].as_str().unwrap().starts_with(blocked));
        let listed: Vec<String> = sqlx::query_scalar("SELECT title FROM blocklist")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(listed, ["Dune.2021"]);
        // It's looked for again when it's still watched for, and says so.
        let said = format!("{blocked}; it isn't monitored, so it wasn't searched for again");
        for _ in 0..200 {
            let message: String = sqlx::query_scalar("SELECT message FROM downloads WHERE id = 3")
                .fetch_one(&pool)
                .await
                .unwrap();
            if message == said {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("it never said what came of searching again");
    }

    #[tokio::test]
    async fn a_held_comic_is_chosen_for_as_a_book_is() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
                 added_at) VALUES (7, 'Saga', 'saga', 0, 1, 'all', 1, 0);
             INSERT INTO downloads (id, infohash, title, wanted_comic_id, decision, state,
                 added_at, updated_at, held)
             VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Saga v01-v03', 7, '{}',
                 'completed', 0, 0, 'Volume 02.cbz: it says it''s Paper Girls');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "POST", "/api/v1/downloads/1/wrong-book", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            (body["state"].as_str(), body["held"].as_str()),
            (Some("failed"), None)
        );
        let listed: Vec<String> = sqlx::query_scalar("SELECT title FROM blocklist")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(listed, ["Saga v01-v03"]);
    }

    #[tokio::test]
    async fn wrong_book_on_a_held_comic_trashes_only_the_volumes_it_placed() {
        let pool = db::open_in_memory().await;
        let token = admin(&pool).await;
        let library = tempfile::tempdir().unwrap();
        let root = library.path();
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'comics', 'comics', ?)",
        )
        .bind(root.to_string_lossy())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(
            "INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
                 added_at) VALUES (7, 'Saga', 'saga', 0, 1, 'all', 1, 0);
             INSERT INTO downloads (id, infohash, title, wanted_comic_id, decision, state,
                 added_at, updated_at, held)
             VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Saga v01-v03', 7, '{}',
                 'completed', 0, 0, 'Saga v03.cbz: it says it''s Paper Girls');",
        )
        .execute(&pool)
        .await
        .unwrap();
        std::fs::create_dir_all(root.join("Saga")).unwrap();
        for rel in ["Saga/Saga v01.cbz", "Saga/Saga v02.cbz"] {
            std::fs::write(root.join(rel), rel).unwrap();
        }
        // Volume 2 came from this download; volume 1 was there already.
        crate::transfer::record_placed(&pool, 1, &root.join("Saga/Saga v02.cbz"))
            .await
            .unwrap();
        let app = routes(pool.clone(), None, None);
        let (status, body) = send(&app, "GET", "/api/v1/downloads", &token).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body[0]["placed"], 1, "{body}");
        let (status, body) = send(&app, "POST", "/api/v1/downloads/1/wrong-book", &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "failed");
        assert_eq!(
            body["message"],
            "an admin said it's the wrong book; the release is blocklisted; \
             the volume it placed is in the library's trash"
        );
        assert!(
            root.join("Saga/Saga v01.cbz").exists(),
            "already there: kept"
        );
        assert!(!root.join("Saga/Saga v02.cbz").exists());
        assert!(root.join(".melete-trash/1/Saga/Saga v02.cbz").exists());
        let trashed: Vec<(String, String)> =
            sqlx::query_as("SELECT rel_path, reason FROM trashed_files")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            trashed,
            [("Saga/Saga v02.cbz".to_owned(), "wrong".to_owned())]
        );
    }
}
