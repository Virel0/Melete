//! Fetching styled subtitles for a series' anime episodes that have none, when an admin asks
//! (`styled_subtitles`), for its Manage page: what's been fetched and what came of each ask, a
//! "find" per series and per episode (looked for one at a time in the background), and removing
//! what was fetched for an episode. Admins only.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::styled_subtitles::{self as styled, Tools};

/// The routes, for admins only. Fetched subtitles are kept in the data folder's subtitles
/// folder; speech is heard with the local AI's models there.
pub fn routes(pool: SqlitePool, ffmpeg: PathBuf, data_dir: &std::path::Path) -> Router {
    with_tools(Tools {
        pool,
        ffmpeg,
        subtitles: data_dir.join("subtitles"),
        models: crate::local_ai::folder(data_dir),
        claims: styled::Claims::default(),
    })
}

/// The routes, working with `tools`.
fn with_tools(tools: Tools) -> Router {
    let auth = AppState {
        pool: tools.pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route(
            "/api/v1/series/{id}/styled-subtitles",
            get(for_series).post(find_for_series),
        )
        .route(
            "/api/v1/files/{id}/styled-subtitles",
            post(find_for_file).delete(remove),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(tools)
}

/// What's been fetched for the series' episodes as they are now, and what came of the last ask
/// for each; and whether a feed address is set, without which nothing can be asked for.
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
    let asks: Vec<Value> = styled::asks_for_series(&tools.pool, id)
        .await?
        .iter()
        .map(|a| {
            json!({
                "file_id": a.file_id,
                "season": a.season,
                "episode": a.episode,
                "state": a.state,
                "reason": a.reason,
                "asked_at": a.asked_at,
            })
        })
        .collect();
    let feed = styled::address(&tools.pool).await?.is_some();
    Ok(Json(json!({ "feed": feed, "fetched": kept, "asks": asks })))
}

/// Refuses to ask while no feed address is set: then nothing is sent anywhere.
async fn require_feed(tools: &Tools) -> Result<(), ApiError> {
    match styled::address(&tools.pool).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::new(
            StatusCode::CONFLICT,
            "no styled subtitles feed address is set; enter one under Settings → Outside services first",
        )),
    }
}

/// Asks for `files` and starts looking for them in the background.
async fn asked(tools: Tools, files: &[i64]) -> Result<Response, ApiError> {
    let newly = styled::ask(&tools.pool, files).await?;
    if !newly.is_empty() {
        tokio::spawn(styled::run(tools, newly));
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "asked": files }))).into_response())
}

/// Looks for styled subtitles for every episode of the series without them.
async fn find_for_series(
    State(tools): State<Tools>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    require_feed(&tools).await?;
    let files: Vec<i64> = crate::subtitles::unstyled(&tools.pool, Some(id))
        .await?
        .iter()
        .map(|u| u.file_id)
        .collect();
    asked(tools, &files).await
}

/// Looks for styled subtitles for one episode without them.
async fn find_for_file(
    State(tools): State<Tools>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let series: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT series_id FROM media_files WHERE id = ? AND missing_since IS NULL",
    )
    .bind(id)
    .fetch_optional(&tools.pool)
    .await?;
    let Some(series) = series else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such file"));
    };
    let unstyled = match series {
        Some(series) => crate::subtitles::unstyled(&tools.pool, Some(series)).await?,
        None => Vec::new(),
    };
    if !unstyled.iter().any(|u| u.file_id == id) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "only an anime episode without styled subtitles can have them fetched; remove those fetched before to look again",
        ));
    }
    require_feed(&tools).await?;
    asked(tools, &[id]).await
}

/// Removes the styled subtitles fetched for a file, unless they're being fetched for it now.
async fn remove(State(tools): State<Tools>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let Some(_claim) = tools.claims.try_take(id) else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "styled subtitles are being fetched for this file; remove them once that's done",
        ));
    };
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
