//! Make room (admins only): the titles suggested for freeing space, each with its action and the
//! space it would free, and the total (`make_room`); and removing a title an admin chooses, its
//! files to the library's trash (`upgrades::remove_title`).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};

/// The route, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/make-room", get(list))
        .route("/api/v1/admin/make-room/delete", post(delete))
        .route("/api/v1/admin/make-room/swap", post(swap))
        .route("/api/v1/admin/make-room/compress", post(compress))
        .route("/api/v1/admin/make-room/auto", get(automatic))
        .route("/api/v1/admin/make-room/auto/undo", post(undo))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

/// The suggestions, the strongest first, and the space they'd free together.
async fn list(State(pool): State<SqlitePool>) -> Result<Json<Value>, ApiError> {
    let extra = crate::make_room::major_studios(&pool).await?;
    let items = crate::make_room::suggestions(&pool, &extra).await?;
    let total: i64 = items.iter().map(|s| s.saves).sum();
    let swapping = crate::make_room::swapping::progress(&pool).await?;
    let compressing = crate::make_room::compressing::progress(&pool).await?;
    // Swaps search and grab only while downloads are on.
    let downloads = crate::settings::value(&pool, "MELETE_DOWNLOADS")
        .await?
        .as_deref()
        == Some("on");
    Ok(Json(json!({
        "saves": total,
        "items": items,
        "swapping": swapping,
        "compressing": compressing,
        "downloads": downloads,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Title {
    /// `movie` or `series`.
    kind: String,
    id: i64,
}

/// Moves a title's files to its library's trash, where they wait 30 days and can be put back.
async fn delete(
    State(pool): State<SqlitePool>,
    Json(title): Json<Title>,
) -> Result<Json<Value>, ApiError> {
    let series = series_of(&title)?;
    match crate::upgrades::remove_title(&pool, series, title.id).await? {
        Ok(removed) => Ok(Json(
            json!({ "files": removed.files, "size": removed.size }),
        )),
        Err(crate::upgrades::NotRemoved::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such title in the library",
        )),
        Err(crate::upgrades::NotRemoved::Failed(why)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("nothing was moved: {why}"),
        )),
        Err(crate::upgrades::NotRemoved::StillMoving(why)) => {
            Err(ApiError::new(StatusCode::CONFLICT, why))
        }
    }
}

/// Starts swapping a title for a smaller release, slowly, and stops it being monitored.
async fn swap(
    State(pool): State<SqlitePool>,
    Json(title): Json<Title>,
) -> Result<Json<Value>, ApiError> {
    let series = series_of(&title)?;
    use crate::make_room::swapping::{self, NotStarted};
    match swapping::start(&pool, series, title.id).await? {
        Ok(files) => Ok(Json(json!({ "files": files }))),
        Err(NotStarted::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such title in the library",
        )),
        Err(NotStarted::NotWanted) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "it isn't on the wanted list, so there's no profile to search with",
        )),
        Err(NotStarted::NothingToSwap) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "it has no files to swap, or every one is being swapped already",
        )),
    }
}

/// Queues a title's H.264 (or older) files to be compressed to HEVC, one at a time.
async fn compress(
    State(pool): State<SqlitePool>,
    Json(title): Json<Title>,
) -> Result<Json<Value>, ApiError> {
    let series = series_of(&title)?;
    use crate::make_room::compressing::{self, NotStarted};
    match compressing::start(&pool, series, title.id).await? {
        Ok(files) => Ok(Json(json!({ "files": files }))),
        Err(NotStarted::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such title in the library",
        )),
        Err(NotStarted::NothingToCompress) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "it has no file that compresses (H.264 or older, not Dolby Vision), or all are queued",
        )),
    }
}

/// The automatic mode: whether it's on, its limits, and what it did in the last 30 days.
async fn automatic(State(pool): State<SqlitePool>) -> Result<Json<Value>, ApiError> {
    use crate::make_room::auto;
    let limits = auto::limits(&pool).await?;
    let on = crate::settings::value(&pool, auto::SETTING)
        .await?
        .as_deref()
        == Some("on");
    Ok(Json(json!({
        "on": on,
        "acting": limits.is_some(),
        "free": limits.map(|l| l.free),
        "daily": limits.map(|l| l.daily),
        "actions": auto::acted(&pool).await?,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    id: i64,
}

/// Undoes one thing the automatic mode did: a title moved to the trash is put back, a swap or
/// compression still waiting is called off.
async fn undo(
    State(pool): State<SqlitePool>,
    Json(body): Json<Undo>,
) -> Result<Json<Value>, ApiError> {
    use crate::make_room::auto::{self, NotUndone};
    match auto::undo(&pool, body.id).await? {
        Ok(undone) => Ok(Json(json!(undone))),
        Err(NotUndone::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "the automatic mode did no such thing",
        )),
        Err(NotUndone::AlreadyUndone) => {
            Err(ApiError::new(StatusCode::CONFLICT, "it's undone already"))
        }
        Err(NotUndone::Failed(why)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("not all of it could be undone: {why}"),
        )),
    }
}

/// Whether a request names a series (or a movie); a 400 for anything else.
fn series_of(title: &Title) -> Result<bool, ApiError> {
    match title.kind.as_str() {
        "movie" => Ok(false),
        "series" => Ok(true),
        _ => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "kind is movie or series",
        )),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};

    async fn get(app: &Router, token: &str) -> (StatusCode, Value) {
        let request = Request::get("/api/v1/admin/make-room")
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

    #[tokio::test]
    async fn admins_see_the_suggestions_and_what_they_free_together() {
        let pool = crate::db::open_in_memory().await;
        let old = crate::db::unix_now() - 730 * 86_400;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
             INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year,
                 seen_generation) VALUES (1, 1, 'A', 'A', 2001, 1), (2, 1, 'B', 'B', 2002, 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, added_at,
                 movie_id, first_seen_generation, seen_generation)
                 VALUES (1, 1, 'A/a.mkv', 3000, 1, {old}, 1, 1, 1),
                     (2, 1, 'B/b.mkv', 5000, 1, {old}, 2, 1, 1);"
        )))
        .execute(&pool)
        .await
        .unwrap();
        let admin = crate::auth::testing::user(&pool, "admin", true).await;
        let viewer = crate::auth::testing::user(&pool, "viewer", false).await;
        let token = |id| {
            let pool = pool.clone();
            async move {
                auth::issue_token(&pool, id, TokenKind::Session, "t")
                    .await
                    .unwrap()
                    .1
            }
        };
        let (admin, viewer) = (token(admin.id).await, token(viewer.id).await);
        let app = routes(pool.clone());
        let (status, body) = get(&app, &admin).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["saves"], 8000);
        assert_eq!(body["items"][0]["action"], "delete");
        assert_eq!(
            body["items"][0]["reasons"],
            json!(["never_watched", "untouched"])
        );
        assert_eq!(
            body["items"][0]["options"],
            json!([{ "action": "delete", "saves": 5000 }]),
            "not wanted: deleting is all it can take"
        );
        assert_eq!(get(&app, &viewer).await.0, StatusCode::FORBIDDEN);

        // Removing one: refused here, as its file was never on disk.
        let delete = |token: &str, body: Value| {
            let request = Request::post("/api/v1/admin/make-room/delete")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let app = app.clone();
            async move { app.oneshot(request).await.unwrap().status() }
        };
        assert_eq!(
            delete(&viewer, json!({ "kind": "movie", "id": 1 })).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            delete(&admin, json!({ "kind": "album", "id": 1 })).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            delete(&admin, json!({ "kind": "movie", "id": 99 })).await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            delete(&admin, json!({ "kind": "movie", "id": 1 })).await,
            StatusCode::CONFLICT,
            "a file not as scanned moves nothing"
        );
        // Swapping one that isn't wanted: there's no profile to search with.
        let swap = Request::post("/api/v1/admin/make-room/swap")
            .header(header::AUTHORIZATION, format!("Bearer {admin}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "kind": "movie", "id": 1 }).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(swap).await.unwrap().status(),
            StatusCode::CONFLICT
        );
        assert_eq!(body["swapping"], json!([]));
        assert_eq!(body["compressing"], json!([]));
        // Compressing one with no probe: nothing compresses.
        let compress = Request::post("/api/v1/admin/make-room/compress")
            .header(header::AUTHORIZATION, format!("Bearer {admin}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "kind": "movie", "id": 1 }).to_string()))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(compress).await.unwrap().status(),
            StatusCode::CONFLICT
        );
    }

    async fn call(app: &Router, token: &str, post: Option<Value>) -> (StatusCode, Value) {
        let request = match post {
            Some(body) => Request::post("/api/v1/admin/make-room/auto/undo")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(body.to_string())),
            None => Request::get("/api/v1/admin/make-room/auto")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty()),
        }
        .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn admins_see_the_automatic_mode_and_undo_what_it_did() {
        let pool = crate::db::open_in_memory().await;
        let admin = crate::auth::testing::user(&pool, "admin", true).await;
        let viewer = crate::auth::testing::user(&pool, "viewer", false).await;
        let admin = auth::issue_token(&pool, admin.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let viewer = auth::issue_token(&pool, viewer.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let app = routes(pool.clone());
        let (status, body) = call(&app, &admin, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({ "on": false, "acting": false, "free": null, "daily": null, "actions": [] })
        );
        assert_eq!(call(&app, &viewer, None).await.0, StatusCode::FORBIDDEN);

        let now = crate::db::unix_now();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO settings (name, value, updated_at) VALUES
                 ('MELETE_MAKE_ROOM_AUTO', 'on', 0), ('MELETE_MAKE_ROOM_AUTO_FREE_GB', '50', 0);
             INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
             INSERT INTO make_room_auto_actions (id, library_id, kind, title_id, title, action,
                 saves, acted_at) VALUES (4, 1, 'movie', 9, 'Film (2001)', 'swap', 5000, {now});"
        )))
        .execute(&pool)
        .await
        .unwrap();
        let (_, body) = call(&app, &admin, None).await;
        assert_eq!(
            (&body["on"], &body["acting"], &body["free"], &body["daily"]),
            (
                &json!(true),
                &json!(true),
                &json!(50_000_000_000_u64),
                &json!(3)
            )
        );
        assert_eq!(body["actions"][0]["title"], "Film (2001)");
        assert_eq!(body["actions"][0]["undone_at"], Value::Null);

        let undo = |token, id| call(&app, token, Some(json!({ "id": id })));
        assert_eq!(undo(&viewer, 4).await.0, StatusCode::FORBIDDEN);
        assert_eq!(undo(&admin, 99).await.0, StatusCode::NOT_FOUND);
        assert_eq!(
            undo(&admin, 4).await,
            (StatusCode::OK, json!({ "restored": 0, "called_off": 0 }))
        );
        assert_eq!(undo(&admin, 4).await.0, StatusCode::CONFLICT);
        let (_, body) = call(&app, &admin, None).await;
        assert!(body["actions"][0]["undone_at"].is_i64());
    }
}
