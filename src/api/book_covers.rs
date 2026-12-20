//! A wanted book's cover, for admins: Open Library's cover of the work it was asked for by,
//! fetched once and kept on the server. Fetched only while Open Library is on; a cover kept
//! already is still served when it's off, and nothing leaves the server for it.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Router, middleware};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::open_library::{self, Client};

#[derive(Clone)]
struct CoverState {
    pool: SqlitePool,
    client: Option<Arc<Client>>,
    /// Where covers are kept.
    dir: PathBuf,
}

/// The route, for admins, keeping covers in `dir` and fetching them with `client`.
pub fn routes(pool: SqlitePool, client: Option<Arc<Client>>, dir: PathBuf) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/wanted/books/{id}/cover", get(cover))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(CoverState { pool, client, dir })
}

fn not_found(message: &str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, message)
}

async fn cover(State(state): State<CoverState>, Path(id): Path<i64>) -> Result<Response, ApiError> {
    let row: Option<(Option<i64>,)> = sqlx::query_as(
        "SELECT o.cover_id FROM wanted_books w
         LEFT JOIN open_library_works o ON o.id = w.ol_work_id
         WHERE w.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((cover_id,)) = row else {
        return Err(not_found("no such wanted book"));
    };
    let Some(cover_id) = cover_id else {
        return Err(not_found("Open Library has no cover for it"));
    };
    let client = match &state.client {
        Some(client) if crate::settings::open_library(&state.pool).await? => Some(&**client),
        _ => None,
    };
    let found = open_library::cover(&state.dir, client, cover_id)
        .await
        .map_err(|err| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("Open Library's cover couldn't be fetched: {err:#}"),
            )
        })?;
    let Some(bytes) = found else {
        return Err(not_found(if client.is_some() {
            "Open Library has no cover for it"
        } else {
            "its cover isn't kept yet, and Open Library is off"
        }));
    };
    Ok((
        [
            (header::CONTENT_TYPE, open_library::content_type(&bytes)),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests;
