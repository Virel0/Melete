//! The rules for book, audiobook and comic releases, and how a release name fares against a
//! wanted book or comic under them (admins), for answering "why wasn't this one taken?".

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::auth::{AppState, require_admin};
use super::{ApiError, bad_request};
use crate::book_release::{self, Decision, Rules};
use crate::db::unix_now;

/// The routes, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route(
            "/api/v1/requests/settings/book-releases",
            get(rules).put(set_rules),
        )
        .route(
            "/api/v1/requests/settings/book-upgrades",
            get(upgrades).put(set_upgrades),
        )
        .route("/api/v1/wanted/books/{id}/release", get(try_book))
        .route("/api/v1/wanted/comics/{id}/release", get(try_comic))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

async fn rules(State(pool): State<SqlitePool>) -> Result<Json<Rules>, ApiError> {
    Ok(Json(book_release::rules(&pool).await?))
}

async fn set_rules(
    State(pool): State<SqlitePool>,
    Json(rules): Json<Rules>,
) -> Result<Json<Rules>, ApiError> {
    if let Some(problem) = rules.problem() {
        return Err(bad_request(&problem));
    }
    book_release::save(&pool, &rules, unix_now()).await?;
    Ok(Json(rules))
}

/// Whether books and comics Melete downloaded are upgraded.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Upgrades {
    on: bool,
}

async fn upgrades(State(pool): State<SqlitePool>) -> Result<Json<Upgrades>, ApiError> {
    let on = book_release::upgrades(&pool).await?;
    Ok(Json(Upgrades { on }))
}

async fn set_upgrades(
    State(pool): State<SqlitePool>,
    Json(asked): Json<Upgrades>,
) -> Result<Json<Upgrades>, ApiError> {
    book_release::set_upgrades(&pool, asked.on, unix_now()).await?;
    Ok(Json(asked))
}

#[derive(Deserialize)]
struct NameQuery {
    name: String,
}

/// The release name asked about, 1 to 500 characters.
fn name(query: &NameQuery) -> Result<&str, ApiError> {
    let name = query.name.trim();
    if name.is_empty() || name.chars().count() > 500 {
        return Err(bad_request("name is 1 to 500 characters"));
    }
    Ok(name)
}

async fn try_book(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Query(query): Query<NameQuery>,
) -> Result<Json<Decision>, ApiError> {
    let name = name(&query)?;
    let wanted = book_release::wanted_book(&pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such wanted book"))?;
    let rules = book_release::rules(&pool).await?;
    Ok(Json(book_release::decide(name, &wanted, &rules)))
}

async fn try_comic(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Query(query): Query<NameQuery>,
) -> Result<Json<Decision>, ApiError> {
    let name = name(&query)?;
    let wanted = book_release::wanted_comic(&pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such wanted comic"))?;
    let rules = book_release::rules(&pool).await?;
    Ok(Json(book_release::decide(name, &wanted, &rules)))
}

#[cfg(test)]
mod tests;
