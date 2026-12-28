//! Wanted books, audiobooks and comics (admins only): what approved book requests put on the
//! wanted list, each with what of it is in a library already, and taking one off the list.
//! A request that led to one taken off can be asked for again.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router, middleware};
use serde::Serialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};

mod chapters;

/// The wanted books and comics routes, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/wanted/books", get(books))
        .route("/api/v1/wanted/books/{id}", delete(remove_book))
        .route("/api/v1/wanted/comics", get(comics))
        .route("/api/v1/wanted/comics/{id}", delete(remove_comic))
        .route(
            "/api/v1/wanted/comics/{id}/chapters",
            get(chapters::chapters).put(chapters::want_chapters),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

/// A wanted book or audiobook.
#[derive(Debug, Serialize, sqlx::FromRow)]
struct WantedBook {
    id: i64,
    /// book or audiobook.
    kind: String,
    title: String,
    author: String,
    isbn: Option<String>,
    /// Open Library's work, when it was asked for by one.
    ol_work_id: Option<String>,
    language: Option<String>,
    library_id: Option<i64>,
    monitored: bool,
    added_at: i64,
    /// Whether a library of its kind has it, by its author and title or an ISBN it's wanted by.
    in_library: bool,
    /// Whether Open Library has a cover for its work, served at `/wanted/books/{id}/cover`.
    cover: bool,
}

async fn books(State(pool): State<SqlitePool>) -> Result<Json<Vec<WantedBook>>, ApiError> {
    let books: Vec<WantedBook> = sqlx::query_as(
        "SELECT w.id, w.kind, w.title, w.author, w.isbn, w.ol_work_id, w.language, w.library_id,
             w.monitored, w.added_at,
             EXISTS (SELECT 1 FROM book_works k
                 JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
                 JOIN libraries l ON l.id = e.library_id
                     AND l.kind = iif(w.kind = 'book', 'books', 'audiobooks')
                 WHERE k.key = w.key OR e.isbn IN
                     (SELECT isbn FROM wanted_book_isbns WHERE wanted_book_id = w.id))
                 AS in_library,
             EXISTS (SELECT 1 FROM open_library_works o
                 WHERE o.id = w.ol_work_id AND o.cover_id IS NOT NULL) AS cover
         FROM wanted_books w ORDER BY w.author COLLATE NOCASE, w.title COLLATE NOCASE, w.id",
    )
    .fetch_all(&pool)
    .await?;
    Ok(Json(books))
}

#[derive(sqlx::FromRow)]
struct ComicRow {
    id: i64,
    title: String,
    manga: bool,
    colour: Option<String>,
    language: Option<String>,
    library_id: Option<i64>,
    monitored: bool,
    wants: String,
    from_volume: Option<String>,
    follow_new: bool,
    added_at: i64,
    mu_series_id: Option<i64>,
    mu_volumes: Option<i64>,
    mu_complete: Option<bool>,
    volumes_seen: Option<i64>,
    chapters_from: Option<f64>,
    /// The volumes listed, as a JSON array.
    volumes: String,
    /// The series' volumes in a comics library, as a JSON array.
    in_library: String,
}

/// A wanted comic or manga series.
#[derive(Debug, Serialize)]
struct WantedComic {
    id: i64,
    title: String,
    manga: bool,
    colour: Option<String>,
    language: Option<String>,
    library_id: Option<i64>,
    monitored: bool,
    /// all, from (its volumes from `from_volume` on) or listed (only `volumes`).
    wants: String,
    from_volume: Option<String>,
    /// Volumes asked for one by one, in order.
    volumes: Vec<String>,
    /// Whether volumes that come out later are wanted.
    follow_new: bool,
    added_at: i64,
    /// MangaUpdates' series, when it was asked for by one.
    mu_series_id: Option<i64>,
    /// How many volumes MangaUpdates says it has, once its page was read.
    mu_volumes: Option<i64>,
    /// Whether MangaUpdates says it's complete, once its page was read.
    mu_complete: Option<bool>,
    /// The last volume release names for the series have shown, once one has.
    volumes_seen: Option<i64>,
    /// The series' volumes in a comics library, in order.
    in_library: Vec<String>,
    /// From which chapter on its chapters are wanted before a volume collects them; None for
    /// none.
    chapters_from: Option<String>,
}

async fn comics(State(pool): State<SqlitePool>) -> Result<Json<Vec<WantedComic>>, ApiError> {
    let rows: Vec<ComicRow> = sqlx::query_as(
        "SELECT w.id, w.title, w.manga, w.colour, w.language, w.library_id, w.monitored,
             w.wants, w.from_volume, w.follow_new, w.added_at, w.mu_series_id,
             m.volumes AS mu_volumes, m.complete AS mu_complete, w.volumes_seen,
             w.chapters_from,
             (SELECT coalesce(json_group_array(number), '[]') FROM
                 (SELECT number FROM wanted_comic_volumes WHERE comic_id = w.id
                  ORDER BY number_order)) AS volumes,
             (SELECT coalesce(json_group_array(series_number), '[]') FROM
                 (SELECT DISTINCT k.series_number, k.series_order FROM book_series s
                  JOIN book_works k ON k.series_id = s.id AND k.series_number IS NOT NULL
                      AND NOT k.chapter
                  JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
                  JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
                  WHERE s.key = w.key ORDER BY k.series_order)) AS in_library
         FROM wanted_comics w LEFT JOIN mangaupdates_series m ON m.id = w.mu_series_id
         ORDER BY w.title COLLATE NOCASE, w.id",
    )
    .fetch_all(&pool)
    .await?;
    let mut comics = Vec::with_capacity(rows.len());
    for row in rows {
        comics.push(WantedComic {
            id: row.id,
            title: row.title,
            manga: row.manga,
            colour: row.colour,
            language: row.language,
            library_id: row.library_id,
            monitored: row.monitored,
            wants: row.wants,
            from_volume: row.from_volume,
            volumes: serde_json::from_str(&row.volumes)?,
            follow_new: row.follow_new,
            added_at: row.added_at,
            mu_series_id: row.mu_series_id,
            mu_volumes: row.mu_volumes,
            mu_complete: row.mu_complete,
            volumes_seen: row.volumes_seen,
            in_library: serde_json::from_str(&row.in_library)?,
            chapters_from: row.chapters_from.map(chapters::written),
        });
    }
    Ok(Json(comics))
}

async fn remove_book(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove(&pool, "wanted_books", id, "no such wanted book").await
}

async fn remove_comic(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove(&pool, "wanted_comics", id, "no such wanted comic").await
}

/// Takes row `id` of `table` (code, never input) off the wanted list.
async fn remove(
    pool: &SqlitePool,
    table: &str,
    id: i64,
    missing: &'static str,
) -> Result<StatusCode, ApiError> {
    let removed = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE id = ?"
    )))
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if removed == 0 {
        return Err(ApiError::new(StatusCode::NOT_FOUND, missing));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
