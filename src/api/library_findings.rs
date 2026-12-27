//! What nothing in the libraries uses, or doesn't look right, and dismissing it (admins only).
//! There's no route here that touches a file.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::library::odd::{self, Finding};

/// Most findings one request dismisses.
const AT_ONCE: usize = 10_000;

/// The routes, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/library-findings", get(list))
        .route("/api/v1/admin/library-findings/dismiss", post(dismiss))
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

#[cfg(test)]
mod tests;
