//! A person's reading preferences, kept per user so they follow them to every app: the colour
//! they want manga in when they ask for one (coloured, black-and-white or either), or none to
//! go by the admins' default for manga.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request};
use crate::book_requests::COLOURS;

/// The routes, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/reading", get(show).put(change))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// A person's reading preferences, as the API gives and takes them.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    /// colour, black_and_white or either; null for the admins' default.
    manga_colour: Option<String>,
}

async fn show(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Reading>, ApiError> {
    let manga_colour: Option<String> =
        sqlx::query_scalar("SELECT manga_colour FROM user_reading WHERE user_id = ?")
            .bind(current.user.id)
            .fetch_optional(&pool)
            .await?
            .flatten();
    Ok(Json(Reading { manga_colour }))
}

async fn change(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<Reading>,
) -> Result<Json<Reading>, ApiError> {
    if body
        .manga_colour
        .as_deref()
        .is_some_and(|c| !COLOURS.contains(&c))
    {
        return Err(bad_request(
            "manga_colour is colour, black_and_white, either or null",
        ));
    }
    sqlx::query(
        "INSERT INTO user_reading (user_id, manga_colour) VALUES (?, ?)
         ON CONFLICT (user_id) DO UPDATE SET manga_colour = excluded.manga_colour",
    )
    .bind(current.user.id)
    .bind(&body.manga_colour)
    .execute(&pool)
    .await?;
    Ok(Json(body))
}
