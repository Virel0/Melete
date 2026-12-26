//! Your viewing and reading history: whether it's kept, deleting it, and what's left out of the
//! stats made of it. Yours alone: an admin has no way to another person's.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::{delete, get, put};
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request};
use crate::own_history::{Kept, forget, forget_sitting, forget_viewing, keep, kept};

mod entries;
mod left_out;

/// The routes, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/history", get(show).put(change).delete(clear))
        .route("/api/v1/me/history/viewings", get(entries::viewings))
        .route(
            "/api/v1/me/history/viewings/{id}",
            delete(entries::delete_viewing),
        )
        .route("/api/v1/me/history/sittings", get(entries::sittings))
        .route(
            "/api/v1/me/history/sittings/{id}",
            delete(entries::delete_sitting),
        )
        .route("/api/v1/me/history/left-out", get(left_out::list))
        .route(
            "/api/v1/me/history/left-out/{kind}/{id}",
            put(left_out::leave_out).delete(left_out::let_in),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

async fn show(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Kept>, ApiError> {
    Ok(Json(kept(&pool, current.user.id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    keeping: bool,
}

async fn change(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<Change>,
) -> Result<Json<Kept>, ApiError> {
    keep(&pool, current.user.id, body.keeping, crate::db::now_ms()).await?;
    Ok(Json(kept(&pool, current.user.id).await?))
}

/// Unknown fields are refused, so a misspelt `from` can't delete more than was asked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    /// Unix seconds: begun at or after this.
    from: Option<i64>,
    /// Unix seconds: begun before this.
    to: Option<i64>,
    #[serde(default)]
    all: bool,
}

async fn clear(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(which): Query<Which>,
) -> Result<Json<Value>, ApiError> {
    let bounded = which.from.is_some() || which.to.is_some();
    if which.all == bounded {
        return Err(bad_request("say from, to or both, or all=true alone"));
    }
    if let (Some(from), Some(to)) = (which.from, which.to)
        && to <= from
    {
        return Err(bad_request("to comes after from"));
    }
    let ms = |seconds: i64| seconds.saturating_mul(1000);
    let (from, to) = (which.from.map(ms), which.to.map(ms));
    let deleted = forget(&pool, current.user.id, from, to).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

#[cfg(test)]
mod tests;
