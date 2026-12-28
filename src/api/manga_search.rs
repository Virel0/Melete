//! Finding a manga series to request on MangaUpdates, for everyone signed in, with MangaUpdates
//! turned on: series by their title, each with how many of its volumes are in a comics library
//! the user may see, and whether it's wanted already or asked for by them already. Only the
//! words typed leave the server. The series found are kept, so a request can name one by its id
//! (`POST /api/v1/requests/books` with `mu_series_id`). A route of its own, as book requests
//! are, so apps that know only films and music never meet a comic in their search results.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request};
use crate::db::unix_now;
use crate::mangaupdates::{self, Client, Found};
use crate::search_keys::fold;

#[derive(Clone)]
struct SearchState {
    pool: SqlitePool,
    client: Option<Arc<Client>>,
}

/// The route, for everyone signed in, searching with `client`.
pub fn routes(pool: SqlitePool, client: Option<Arc<Client>>) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/requests/search/manga", get(search))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(SearchState { pool, client })
}

#[derive(Deserialize)]
struct SearchQuery {
    /// The series' title.
    q: String,
}

/// A series found, as the user is shown it.
#[derive(Debug, Serialize)]
struct MangaCandidate {
    title: String,
    /// Manga, Manhwa, Manhua and so on, as MangaUpdates says.
    kind: Option<String>,
    year: Option<i64>,
    mu_series_id: i64,
    /// How many of its volumes are in a comics library the user may see.
    volumes_in_library: i64,
    /// On the wanted list already.
    wanted: bool,
    /// Asked for by the user already, and not declined.
    requested: bool,
}

async fn search(
    State(state): State<SearchState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<MangaCandidate>>, ApiError> {
    if !(1..=300).contains(&query.q.trim().chars().count()) {
        return Err(bad_request("q is 1 to 300 characters"));
    }
    let client = match &state.client {
        Some(client) if crate::settings::mangaupdates(&state.pool).await? => client,
        _ => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "MangaUpdates is off; an admin can turn it on under Outside services",
            ));
        }
    };
    let found = client
        .search(query.q.trim())
        .await
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err.to_string()))?;
    mangaupdates::keep_found(&state.pool, &found, unix_now()).await?;
    let mut shown = Vec::with_capacity(found.len());
    for series in found {
        shown.push(candidate(&state.pool, &current, series).await?);
    }
    Ok(Json(shown))
}

/// `series` as the user is shown it.
async fn candidate(
    pool: &SqlitePool,
    current: &CurrentUser,
    series: Found,
) -> anyhow::Result<MangaCandidate> {
    let seen = current.access.edition_sql("e");
    let prefix = format!("series:{}\u{1f}", fold(&series.title));
    let volumes_in_library: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(DISTINCT w.id) FROM book_works w
             JOIN book_editions e ON e.work_id = w.id AND e.missing_since IS NULL
             JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
         WHERE substr(w.key, 1, length(?1)) = ?1 AND NOT w.chapter AND {seen}"
    )))
    .bind(&prefix)
    .fetch_one(pool)
    .await?;
    let wanted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM wanted_comics WHERE key = ? OR mu_series_id = ?)",
    )
    .bind(fold(&series.title))
    .bind(series.id)
    .fetch_one(pool)
    .await?;
    let requested: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM requests WHERE user_id = ? AND kind = 'comic'
             AND state != 'declined' AND (mu_series_id = ? OR lower(title) = lower(?)))",
    )
    .bind(current.user.id)
    .bind(series.id)
    .bind(&series.title)
    .fetch_one(pool)
    .await?;
    Ok(MangaCandidate {
        title: series.title,
        kind: series.kind,
        year: series.year,
        mu_series_id: series.id,
        volumes_in_library,
        wanted,
        requested,
    })
}

#[cfg(test)]
mod tests;
