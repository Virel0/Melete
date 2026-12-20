//! Finding a book or audiobook to request on Open Library, for everyone signed in, with Open
//! Library turned on: works by their title (and author, when given), each marked in a library
//! the user may see, wanted already, or asked for by them already. Only the words typed leave
//! the server. The works found are kept, so a request can name one by its id
//! (`POST /api/v1/requests/books` with `ol_work_id`). A route of its own, as book requests
//! are, so apps that know only films and music never meet a book in their search results.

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
use crate::open_library::{self, Client, Work};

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
        .route("/api/v1/requests/search/books", get(search))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(SearchState { pool, client })
}

#[derive(Deserialize)]
struct SearchQuery {
    /// book or audiobook.
    kind: String,
    /// The title.
    q: String,
    author: Option<String>,
}

/// A work found, as the user is shown it.
#[derive(Debug, Serialize)]
struct BookCandidate {
    kind: String,
    title: String,
    author: String,
    year: Option<i64>,
    ol_work_id: String,
    /// In a library of its kind the user may see, by its author and title or an edition's ISBN.
    in_library: bool,
    /// On the wanted list already, as a book of its kind.
    wanted: bool,
    /// Asked for by the user already, and not declined.
    requested: bool,
}

async fn search(
    State(state): State<SearchState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<BookCandidate>>, ApiError> {
    if query.kind != "book" && query.kind != "audiobook" {
        return Err(bad_request("kind is book or audiobook"));
    }
    let words = |text: &str| (1..=300).contains(&text.trim().chars().count());
    if !words(&query.q) || query.author.as_deref().is_some_and(|a| !words(a)) {
        return Err(bad_request("q and author are 1 to 300 characters"));
    }
    let client = match &state.client {
        Some(client) if crate::settings::open_library(&state.pool).await? => client,
        _ => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "Open Library is off; an admin can turn it on under Outside services",
            ));
        }
    };
    let author = query.author.as_deref().map(str::trim);
    let found = client
        .search_with_covers(query.q.trim(), author)
        .await
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err.to_string()))?;
    let works: Vec<Work> = found.iter().map(|(work, _)| work.clone()).collect();
    open_library::keep(&state.pool, &works, unix_now()).await?;
    let covers: Vec<(&str, Option<i64>)> = found
        .iter()
        .map(|(work, cover)| (work.id.as_str(), *cover))
        .collect();
    open_library::keep_covers(&state.pool, &covers).await?;
    let mut found = Vec::with_capacity(works.len());
    for work in works {
        found.push(candidate(&state.pool, &current, &query.kind, work).await?);
    }
    Ok(Json(found))
}

/// `work` as the user is shown it, for a request of `kind`.
async fn candidate(
    pool: &SqlitePool,
    current: &CurrentUser,
    kind: &str,
    work: Work,
) -> anyhow::Result<BookCandidate> {
    let isbns: Vec<&String> = work.isbns.iter().collect();
    let in_library = crate::book_requests::work_in_library(
        pool,
        &current.access,
        kind,
        &work.author,
        &work.title,
        &isbns,
    )
    .await?;
    let key = crate::book_requests::book_key(&work.author, &work.title);
    let wanted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM wanted_books WHERE kind = ? AND (key = ? OR ol_work_id = ?))",
    )
    .bind(kind)
    .bind(&key)
    .bind(&work.id)
    .fetch_one(pool)
    .await?;
    let requested: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM requests WHERE user_id = ? AND kind = ?
             AND state != 'declined' AND (ol_work_id = ?
                 OR lower(title || '␟' || author) = lower(? || '␟' || ?)))",
    )
    .bind(current.user.id)
    .bind(kind)
    .bind(&work.id)
    .bind(&work.title)
    .bind(&work.author)
    .fetch_one(pool)
    .await?;
    Ok(BookCandidate {
        kind: kind.to_owned(),
        title: work.title,
        author: work.author,
        year: work.year,
        ol_work_id: work.id,
        in_library,
        wanted,
        requested,
    })
}

#[cfg(test)]
mod tests;
