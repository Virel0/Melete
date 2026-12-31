//! Books and comics for the reader apps: what's in the libraries a person may see, in the shape
//! the apps read (one entry per readable edition, each with the path its manifest, pages and
//! chapters are under). Copy-protected files, files that couldn't be read and formats not
//! served yet aren't listed.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_playback, require_reader, require_user};

/// The routes, for signed-in users, and the OPDS catalogues for reading keys too (wrong keys
/// counted in `limiter`, as other sign-ins are): pages are cached under `data_dir`'s `books`
/// and drawn by `ffmpeg`, a PDF's by Melete itself in a process of its own.
pub fn routes_counting(
    pool: SqlitePool,
    data_dir: &std::path::Path,
    ffmpeg: PathBuf,
    limiter: Arc<crate::auth::LoginLimiter>,
) -> Router {
    let renderer = crate::books::pdf::renderer().cloned();
    routes_limited(pool, data_dir.join("books"), ffmpeg, renderer, limiter)
}

/// [`routes_counting`], with wrong reading keys counted apart.
#[cfg(test)]
pub(super) fn routes(pool: SqlitePool, cache: PathBuf, ffmpeg: PathBuf) -> Router {
    let renderer = crate::books::pdf::renderer().cloned();
    routes_limited(pool, cache, ffmpeg, renderer, Arc::default())
}

/// [`routes`], with PDFs drawn by `renderer` (none draws no PDF page).
#[cfg(test)]
pub(super) fn routes_with(
    pool: SqlitePool,
    cache: PathBuf,
    ffmpeg: PathBuf,
    renderer: Option<PathBuf>,
) -> Router {
    routes_limited(pool, cache, ffmpeg, renderer, Arc::default())
}

fn routes_limited(
    pool: SqlitePool,
    cache: PathBuf,
    ffmpeg: PathBuf,
    renderer: Option<PathBuf>,
    limiter: Arc<crate::auth::LoginLimiter>,
) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    let pages = pages::Pages {
        pool: pool.clone(),
        cache,
        ffmpeg,
        renderer,
        drawing: Arc::new(Semaphore::new(pages::DRAWING)),
        tally: Arc::default(),
    };
    let editions = Router::new()
        .route(
            "/api/v1/books/editions/{id}/manifest.json",
            get(pages::manifest),
        )
        .route("/api/v1/books/editions/{id}/{file}", get(pages::file))
        .route(
            "/api/v1/books/editions/{id}/chapters/{file}",
            get(pages::chapter),
        )
        .route(
            "/api/v1/books/editions/{id}/images/{file}",
            get(pages::image),
        )
        .route(
            "/api/v1/books/editions/{id}/panels/{file}",
            get(pages::panels),
        )
        .route("/api/v1/books/editions/{id}/pace", get(pages::pace))
        .route("/api/v1/books/editions/{id}/moods", get(pages::moods))
        .route(
            "/api/v1/books/editions/{id}/read-along",
            get(pages::read_along),
        )
        .route(
            "/api/v1/books/editions/{id}/read-along/{audiobook}/{file}",
            get(pages::read_along_chapter),
        )
        .route(
            "/api/v1/books/editions/{id}/illustrations",
            get(pages::illustrations),
        )
        .route(
            "/api/v1/books/editions/{id}/audio/{file}",
            get(pages::audio),
        )
        .with_state(pages.clone());
    // Keeping a place or marks, and asking for a stream link, are playback, as for films and
    // music; reading them needs only read.
    let progress = Router::new()
        .route(
            "/api/v1/books/editions/{id}/progress",
            get(pages::progress).put(pages::put_progress),
        )
        .route("/api/v1/books/progress", get(pages::progress_list))
        .route("/api/v1/books/read", put(pages::mark_read))
        .route(
            "/api/v1/books/marks",
            get(pages::marks)
                .post(pages::send_marks)
                .layer(DefaultBodyLimit::max(pages::MOST_MARK_BYTES)),
        )
        .route(
            "/api/v1/books/editions/{id}/audio/{file}/play",
            post(pages::play),
        )
        .with_state(pages.clone())
        .route_layer(middleware::from_fn_with_state(
            auth.clone(),
            require_playback,
        ));
    let reading = AppState {
        pool: pool.clone(),
        limiter,
    };
    let opds = opds_routes(pool.clone(), pages.clone())
        .route_layer(middleware::from_fn_with_state(reading, require_reader));
    Router::new()
        .route("/api/v1/books/library", get(library))
        .with_state(pool)
        .merge(editions)
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .merge(progress)
        // The link is the credential: players that can't send headers use it as it is.
        .merge(
            Router::new()
                .route("/api/v1/books/stream/{token}", get(pages::stream))
                .with_state(pages),
        )
        .merge(opds)
}

/// The OPDS catalogues' feeds (2.0 and 1.2), and each edition's file, cover and pages.
fn opds_routes(pool: SqlitePool, pages: pages::Pages) -> Router {
    Router::new()
        .route("/api/v1/books/opds/v2/catalog.json", get(opds::catalog))
        .route(
            "/api/v1/books/opds/v2/publications.json",
            get(opds::publications),
        )
        .route(
            "/api/v1/books/opds/v1.2/catalog.xml",
            get(opds::catalog_xml),
        )
        .route(
            "/api/v1/books/opds/v1.2/publications.xml",
            get(opds::publications_xml),
        )
        .route("/api/v1/books/opds/v1.2/search.xml", get(opds::search_xml))
        .with_state(pool)
        .merge(
            Router::new()
                .route(
                    "/api/v1/books/opds/editions/{id}/download",
                    get(pages::download),
                )
                .route(
                    "/api/v1/books/opds/editions/{id}/cover.jpg",
                    get(pages::cover),
                )
                .route(
                    "/api/v1/books/opds/editions/{id}/pages/{number}",
                    get(pages::stream_page),
                )
                .with_state(pages),
        )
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
    /// A comic's volume in its series, when it's a whole number; none for a single chapter.
    volume: Option<i64>,
    year: Option<i64>,
    /// A comic's pages.
    pages: Option<i64>,
    /// Whether a comic's pages can be fetched: once each page's size is known.
    prepared: Option<bool>,
    title: String,
    /// Its first author.
    author: Option<String>,
    /// A book's number in its series, when it's a whole number.
    position: Option<i64>,
    /// A book's words and chapters, once known.
    words: Option<i64>,
    chapters: Option<i64>,
    /// Its number in its series as written ("10.5"); a comic's single chapter starts with c
    /// ("c12").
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
    /// Whether it's one chapter of a comic.
    chapter: bool,
    published: Option<String>,
    pages: Option<i64>,
    language: Option<String>,
    authors: String,
    /// Whether every page has its size.
    sized: bool,
    /// A book's words and chapters, once read.
    words: Option<i64>,
    chapters: Option<i64>,
}

/// `GET /api/v1/books/library`'s options.
#[derive(Deserialize)]
struct LibraryQuery {
    /// At most this many, the first in order: `limit=1` tells whether there's anything to read.
    limit: Option<u32>,
}

async fn library(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Vec<LibraryEntry>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.library_id, l.kind AS library_kind, e.format, e.title,
             s.name AS series, w.series_number, w.series_order, w.chapter,
             e.published, e.pages, e.language,
             (SELECT json_group_array(name) FROM (SELECT p.name FROM book_credits c
                  JOIN book_people p ON p.id = c.person_id
                  WHERE c.edition_id = e.id AND c.role = 'author' ORDER BY c.position))
                 AS authors,
             NOT EXISTS (SELECT 1 FROM book_pages g WHERE g.edition_id = e.id AND g.width IS NULL)
                 AS sized,
             (SELECT sum(words) FROM book_chapters h WHERE h.edition_id = e.id) AS words,
             (SELECT nullif(count(*), 0) FROM book_chapters h WHERE h.edition_id = e.id)
                 AS chapters
         FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND ((l.kind = 'books' AND e.format = 'epub')
                OR (l.kind = 'comics' AND e.format IN ('cbz', 'cbr', 'cb7', 'images', 'pdf')))
           AND {}
         ORDER BY coalesce(s.name, e.title) COLLATE NOCASE, w.chapter, w.series_order,
             e.title COLLATE NOCASE, e.id
         LIMIT ?",
        current.access.edition_sql("e")
    )))
    .bind(query.limit.map_or(-1, i64::from))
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
        volume: whole.filter(|_| comic && !row.chapter),
        year,
        pages: row.pages.filter(|_| comic),
        prepared: comic.then_some(row.sized && row.pages.is_some_and(|p| p > 0)),
        title: row.title,
        author: authors.first().cloned(),
        position: whole.filter(|_| !comic),
        words: row.words.filter(|_| !comic),
        chapters: row.chapters.filter(|_| !comic),
        number: row.series_number,
        authors,
        format: row.format,
        language: row.language,
        library_id: row.library_id,
    })
}

mod opds;
mod pages;
pub(super) use pages::put_moods;
#[cfg(test)]
mod tests;
