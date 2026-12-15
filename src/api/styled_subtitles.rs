//! Styled subtitles fetched for a series' anime episodes (`styled_subtitles`), for its Manage
//! page: what's been fetched, and removing what was fetched for an episode. Admins only.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router, middleware};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::styled_subtitles::{self as styled, Tools};

/// The routes, for admins only. Fetched subtitles are kept in the data folder's subtitles
/// folder.
pub fn routes(pool: SqlitePool, data_dir: &std::path::Path) -> Router {
    let subtitles = data_dir.join("subtitles");
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/series/{id}/styled-subtitles", get(for_series))
        .route("/api/v1/files/{id}/styled-subtitles", delete(remove))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(Tools { pool, subtitles })
}

/// What's been fetched for the series' episodes as they are now, and whether a feed address is
/// set.
async fn for_series(
    State(tools): State<Tools>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let kept: Vec<Value> = styled::for_series(&tools.pool, id)
        .await?
        .iter()
        .map(|(season, episode, k)| {
            json!({
                "file_id": k.file_id,
                "season": season,
                "episode": episode,
                "track": styled::track_id(&k.language),
                "language": k.language,
                "from": k.source,
                "release": k.release,
                "fitted_by": k.fitted_by,
                "shifts": k.pieces.iter().map(|p| json!({"from": p.from, "seconds": p.offset})).collect::<Vec<_>>(),
                "lines": k.lines,
                "matched": k.matched,
                "fonts": k.fonts.len(),
                "fetched_at": k.fetched_at,
            })
        })
        .collect();
    let feed = styled::address(&tools.pool).await?.is_some();
    Ok(Json(json!({ "feed": feed, "fetched": kept })))
}

/// Removes the styled subtitles fetched for a file.
async fn remove(State(tools): State<Tools>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    if styled::remove(&tools.pool, &tools.subtitles, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no styled subtitles were fetched for this file",
        ))
    }
}

#[cfg(test)]
mod tests;
