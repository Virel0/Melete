//! KOReader's progress sync, under `/api/v1/koreader` (KOReader's "custom sync server" is set
//! to that address). For now `GET /users/auth`, which KOReader asks to check the user name and
//! key. A reader signs in with a reading key ([`super::auth::require_reader`]); KOReader's own
//! sign-up isn't offered, as keys are made on the person's account page.

use std::sync::Arc;

use axum::routing::get;
use axum::{Json, Router, middleware};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, require_reader};

/// The routes, for a person's reading key or a token that reaches them.
pub fn routes(pool: SqlitePool, limiter: Arc<crate::auth::LoginLimiter>) -> Router {
    let auth = AppState { pool, limiter };
    Router::new()
        .route("/api/v1/koreader/users/auth", get(authorized))
        .route_layer(middleware::from_fn_with_state(auth, require_reader))
}

/// `GET /api/v1/koreader/users/auth`: the key is right (the layer checked it).
async fn authorized() -> Json<Value> {
    Json(json!({ "authorized": "OK" }))
}

#[cfg(test)]
mod tests;
