//! Adding a book or comic file one has to a library: whether one may and where to, sending the
//! file, saying what it is, or dropping it again; and, for admins, who may.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_admin, require_user};
use crate::books::uploads::{self as uploads, Details, Person, Refused, Seen, Uploads};

#[derive(Clone)]
struct UploadState {
    pool: SqlitePool,
    folder: PathBuf,
    uploads: Arc<Uploads>,
}

/// The routes, receiving files into `folder` and keeping what waits in `uploads`, which
/// outlasts the API being set up afresh.
pub fn routes(pool: SqlitePool, folder: PathBuf, uploads: Arc<Uploads>) -> Router {
    // What a restart left behind.
    uploads.sweep(&folder);
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    let admin = Router::new()
        .route("/api/v1/books/uploads/people", get(people))
        .route("/api/v1/books/uploads/people/{id}", put(allow))
        .route_layer(middleware::from_fn_with_state(auth.clone(), require_admin));
    Router::new()
        .route("/api/v1/books/uploads", get(options).post(receive))
        .route("/api/v1/books/uploads/{id}", post(add).delete(drop_one))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .merge(admin)
        .with_state(UploadState {
            pool,
            folder,
            uploads,
        })
}

impl From<Refused> for ApiError {
    fn from(refused: Refused) -> Self {
        let (status, why) = match refused {
            Refused::NotAllowed => (
                StatusCode::FORBIDDEN,
                "an admin hasn't let you add files".into(),
            ),
            Refused::Invalid(why) => (StatusCode::BAD_REQUEST, why),
            Refused::TooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("a file is at most {} GB", uploads::MOST_BYTES >> 30),
            ),
            Refused::Busy => (
                StatusCode::TOO_MANY_REQUESTS,
                "too many of your files wait to be added; finish or drop one first".into(),
            ),
            Refused::Full => (
                StatusCode::INSUFFICIENT_STORAGE,
                "there isn't enough room for it on the server".into(),
            ),
            Refused::NotFound => (
                StatusCode::NOT_FOUND,
                "that file isn't waiting to be added any more; send it again".into(),
            ),
            Refused::Conflict(why) => (StatusCode::CONFLICT, why),
        };
        ApiError::new(status, why)
    }
}

/// A library files may go in.
#[derive(Serialize, sqlx::FromRow)]
struct Library {
    id: i64,
    name: String,
    /// books or comics.
    kind: String,
}

/// Whether one may add files, which, and to which libraries.
#[derive(Serialize)]
struct Options {
    allowed: bool,
    max_bytes: u64,
    formats: &'static [&'static str],
    libraries: Vec<Library>,
}

async fn options(
    State(state): State<UploadState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Options>, ApiError> {
    let libraries = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.id, l.name, l.kind FROM libraries l
         WHERE l.kind IN ('books', 'comics') AND {} ORDER BY l.kind, l.id",
        current.access.library_sql("l.id")
    )))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(Options {
        allowed: uploads::may_add(&state.pool, &current.user).await?,
        max_bytes: uploads::MOST_BYTES,
        formats: uploads::formats(),
        libraries,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    /// The file's name, with its extension.
    name: String,
}

async fn receive(
    State(state): State<UploadState>,
    Extension(current): Extension<CurrentUser>,
    Query(named): Query<Named>,
    body: Body,
) -> Result<Json<Seen>, ApiError> {
    let UploadState {
        pool,
        folder,
        uploads: waiting,
    } = &state;
    let file = (named.name.as_str(), body);
    Ok(Json(
        uploads::receive(pool, waiting, folder, &current.user, file).await??,
    ))
}

async fn add(
    State(state): State<UploadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
    Json(details): Json<Details>,
) -> Result<Json<Value>, ApiError> {
    let library_id = uploads::add(
        &state.pool,
        &state.uploads,
        &state.folder,
        (&current.user, &current.access),
        (&id, &details),
    )
    .await??;
    Ok(Json(json!({ "library_id": library_id })))
}

async fn drop_one(
    State(state): State<UploadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.uploads.drop_one(&state.folder, current.user.id, &id) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Refused::NotFound.into())
    }
}

async fn people(State(state): State<UploadState>) -> Result<Json<Vec<Person>>, ApiError> {
    Ok(Json(uploads::people(&state.pool).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    allowed: bool,
}

async fn allow(
    State(state): State<UploadState>,
    Path(id): Path<i64>,
    Json(body): Json<Allow>,
) -> Result<StatusCode, ApiError> {
    if uploads::allow(&state.pool, id, body.allowed).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(StatusCode::NOT_FOUND, "no such user"))
    }
}

#[cfg(test)]
mod tests;
