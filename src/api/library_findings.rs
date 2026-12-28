//! What nothing in the libraries uses, or doesn't look right (admins only): dismissing it,
//! moving files an admin picked to their library's trash (`upgrades::trash_found`), or having
//! every file read whole (`library::full_check`).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::library::full_check::{self, Status};
use crate::library::odd::{self, Finding};

/// Most findings one request dismisses.
const AT_ONCE: usize = 10_000;
/// Most files one request moves to the trash.
const MOVED_AT_ONCE: usize = 1_000;

/// The routes, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/library-findings", get(list))
        .route("/api/v1/admin/library-findings/dismiss", post(dismiss))
        .route("/api/v1/admin/library-findings/trash", post(trash))
        .route(
            "/api/v1/admin/library-findings/full-check",
            get(full_check).post(set_full_check),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

#[derive(Deserialize)]
struct Which {
    #[serde(default)]
    dismissed: bool,
}

async fn list(
    State(pool): State<SqlitePool>,
    Query(which): Query<Which>,
) -> Result<Json<Vec<Finding>>, ApiError> {
    Ok(Json(odd::list(&pool, which.dismissed).await?))
}

#[derive(Deserialize)]
struct Asked {
    ids: Vec<i64>,
    dismissed: bool,
}

#[derive(Serialize)]
struct Changed {
    changed: u64,
}

async fn dismiss(
    State(pool): State<SqlitePool>,
    Json(asked): Json<Asked>,
) -> Result<Json<Changed>, ApiError> {
    if asked.ids.len() > AT_ONCE {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "at most 10,000 findings at once",
        ));
    }
    let changed = odd::dismiss(&pool, &asked.ids, asked.dismissed).await?;
    Ok(Json(Changed { changed }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Picked {
    ids: Vec<i64>,
}

/// Moves the picked files to their library's trash, where they wait 30 days and can be put back.
async fn trash(
    State(pool): State<SqlitePool>,
    Json(picked): Json<Picked>,
) -> Result<Json<crate::upgrades::FoundMoved>, ApiError> {
    if picked.ids.len() > MOVED_AT_ONCE {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "at most 1,000 files at once",
        ));
    }
    Ok(Json(
        crate::upgrades::trash_found(&pool, &picked.ids).await?,
    ))
}

/// Where the fuller check of the libraries stands.
async fn full_check(State(pool): State<SqlitePool>) -> Result<Json<Status>, ApiError> {
    Ok(Json(full_check::status(&pool).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    run: bool,
    #[serde(default)]
    everything: bool,
}

/// Turns the fuller check on or off, and says where it stands.
async fn set_full_check(
    State(pool): State<SqlitePool>,
    Json(check): Json<Check>,
) -> Result<Json<Status>, ApiError> {
    if check.run {
        full_check::start(&pool, check.everything).await?;
    } else {
        full_check::stop(&pool).await?;
    }
    Ok(Json(full_check::status(&pool).await?))
}

#[cfg(test)]
mod tests;
