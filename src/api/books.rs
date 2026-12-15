//! Books and comics for the reader apps: what's in the libraries a person may see, in the shape
//! the apps read (one entry per readable edition, each with the path its manifest, pages and
//! chapters are under). Copy-protected files, files that couldn't be read and formats not
//! served yet aren't listed.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Serialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};

/// The routes, for signed-in users.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/books/library", get(library))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// One readable edition, as the reader apps list it.
#[derive(Debug, Serialize, PartialEq)]
pub(super) struct LibraryEntry {
    /// `book` (an ebook) or `manga` (a comic, manga or not).
    kind: &'static str,
    /// The edition's id, as text.
    id: String,
    /// Its series, or its own title when it has none.
    series: String,
    /// Where its manifest and resources are, relative to the server's address.
    path: String,
    /// A comic's number in its series, when it's a whole number.
    volume: Option<i64>,
    year: Option<i64>,
    /// A comic's pages.
    pages: Option<i64>,
    /// Whether a comic's pages can be fetched.
    prepared: Option<bool>,
    title: String,
    /// Its first author.
    author: Option<String>,
    /// A book's number in its series, when it's a whole number.
    position: Option<i64>,
    /// A book's words and chapters, once known.
    words: Option<i64>,
    chapters: Option<i64>,
    /// Its number in its series as written ("10.5").
    number: Option<String>,
    /// Every author, in order.
    authors: Vec<String>,
    format: String,
    language: Option<String>,
    library_id: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    library_id: i64,
    library_kind: String,
    format: String,
    title: String,
    series: Option<String>,
    series_number: Option<String>,
    series_order: Option<f64>,
    published: Option<String>,
    pages: Option<i64>,
    language: Option<String>,
    authors: String,
}

async fn library(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Vec<LibraryEntry>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.library_id, l.kind AS library_kind, e.format, e.title,
             s.name AS series, w.series_number, w.series_order, e.published, e.pages, e.language,
             (SELECT json_group_array(name) FROM (SELECT p.name FROM book_credits c
                  JOIN book_people p ON p.id = c.person_id
                  WHERE c.edition_id = e.id AND c.role = 'author' ORDER BY c.position))
                 AS authors
         FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND ((l.kind = 'books' AND e.format = 'epub')
                OR (l.kind = 'comics' AND e.format IN ('cbz', 'images')))
           AND {}
         ORDER BY coalesce(s.name, e.title) COLLATE NOCASE, w.series_order, e.title COLLATE NOCASE,
             e.id",
        current.access.edition_sql("e")
    )))
    .fetch_all(&pool)
    .await?;
    let entries = rows
        .into_iter()
        .map(entry)
        .collect::<Result<_, ApiError>>()?;
    Ok(Json(entries))
}

fn entry(row: Row) -> Result<LibraryEntry, ApiError> {
    let comic = row.library_kind == "comics";
    let authors: Vec<String> = serde_json::from_str(&row.authors)?;
    let whole = row
        .series_order
        .filter(|n| n.fract() == 0.0 && n.abs() < 1e12)
        .map(|n| n as i64);
    let year = row
        .published
        .as_deref()
        .and_then(|p| p.get(..4))
        .and_then(|y| y.parse().ok());
    Ok(LibraryEntry {
        kind: if comic { "manga" } else { "book" },
        id: row.id.to_string(),
        series: row.series.unwrap_or_else(|| row.title.clone()),
        path: format!("api/v1/books/editions/{}/", row.id),
        volume: whole.filter(|_| comic),
        year,
        pages: row.pages.filter(|_| comic),
        // Pages are served from the next step on; until then a comic is listed, not readable.
        prepared: comic.then_some(false),
        title: row.title,
        author: authors.first().cloned(),
        position: whole.filter(|_| !comic),
        words: None,
        chapters: None,
        number: row.series_number,
        authors,
        format: row.format,
        language: row.language,
        library_id: row.library_id,
    })
}

#[cfg(test)]
mod tests;
