//! What the books, audiobooks and comics libraries hold, for admins (Manage, Books, Library):
//! each comic series, and each book and audiobook, with its files and what's wrong with any
//! Melete can't open. The shelf readers get (`super::books`) leaves those out; this is where an
//! admin sees why a file isn't on it. Read from the last scan; nothing on disk is touched.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};

mod titles;

/// Titles given at once, and the most.
const PAGE: i64 = 50;
const MOST: i64 = 200;

/// The route, for admins only.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/manage/books", get(managed))
        .route("/api/v1/manage/books/titles", get(titles::list))
        .route("/api/v1/manage/books/titles/{id}", get(titles::one))
        .route("/api/v1/manage/books/selection", post(titles::change))
        .route(
            "/api/v1/manage/books/editions/{id}/moods",
            put(super::books::put_moods),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

/// Which titles to list.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Show {
    Books,
    Comics,
    Audiobooks,
    /// Those with a file Melete can't open.
    Problems,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sort {
    #[default]
    Title,
    /// Those with the newest file first, by when a scan first found it.
    Newest,
    /// The largest first.
    Size,
}

impl Sort {
    fn sql(self) -> &'static str {
        match self {
            Self::Title => "title COLLATE NOCASE, id",
            Self::Newest => "newest DESC, title COLLATE NOCASE, id",
            Self::Size => "size DESC, title COLLATE NOCASE, id",
        }
    }
}

/// Unknown fields are refused, so a misspelt filter isn't everything.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    show: Option<Show>,
    /// Words in a title or an author's name.
    q: Option<String>,
    #[serde(default)]
    sort: Sort,
    limit: Option<i64>,
    #[serde(default)]
    offset: i64,
}

/// A page of what's held.
#[derive(Debug, Serialize)]
struct Managed {
    /// How many match, whatever the page.
    total: i64,
    /// How many there are of each, whatever is asked for.
    counts: Counts,
    items: Vec<Held>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Counts {
    all: i64,
    books: i64,
    comics: i64,
    audiobooks: i64,
    problems: i64,
}

/// A comic series, or a book or audiobook.
#[derive(Debug, Serialize, sqlx::FromRow)]
struct Held {
    /// `book`, `comic`, `manga` or `audiobook`.
    kind: String,
    title: String,
    author: Option<String>,
    size: i64,
    /// Files Melete can't open.
    problems: i64,
    /// An edition whose cover stands for it.
    cover: Option<i64>,
    #[serde(skip)]
    id: String,
    #[sqlx(skip)]
    files: Vec<File>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct File {
    /// Its edition.
    id: i64,
    #[serde(skip)]
    of: String,
    library: String,
    /// Within its library.
    path: String,
    format: String,
    size: i64,
    /// Why Melete can't open it.
    problem: Option<String>,
}

/// SQL: every file present, with the title it's shown under: its series for a comic that has
/// one, else its work.
const FILES: &str = "files AS (
    SELECT e.id AS edition, l.kind || CASE
               WHEN l.kind = 'comics' AND w.series_id IS NOT NULL THEN ':s' || w.series_id
               ELSE ':w' || w.id END AS id,
        CASE l.kind WHEN 'books' THEN 'book' WHEN 'audiobooks' THEN 'audiobook'
            ELSE iif(l.category IS 'manga', 'manga', 'comic') END AS kind,
        CASE WHEN l.kind = 'comics' THEN coalesce(s.name, w.title) ELSE w.title END AS title,
        l.name AS library, e.rel_path, e.format, e.size, e.first_seen_generation, e.cover,
        w.chapter, w.series_order,
        CASE WHEN e.drm = 1 THEN 'it''s copy-protected, so it isn''t opened'
             ELSE e.read_error END AS problem
    FROM book_editions e
    JOIN libraries l ON l.id = e.library_id
    JOIN book_works w ON w.id = e.work_id
    LEFT JOIN book_series s ON s.id = w.series_id
    WHERE e.missing_since IS NULL),
titles AS (
    SELECT id, min(kind) AS kind, min(title) AS title, sum(size) AS size,
        count(problem) AS problems, max(first_seen_generation) AS newest,
        (SELECT p.name FROM files f JOIN book_credits c ON c.edition_id = f.edition
             AND c.role = 'author' JOIN book_people p ON p.id = c.person_id
         WHERE f.id = files.id ORDER BY c.position, f.edition LIMIT 1) AS author,
        (SELECT f.edition FROM files f WHERE f.id = files.id AND f.cover IS NOT NULL
             AND f.problem IS NULL AND f.format IN ('epub', 'pdf', 'cbz', 'images')
         ORDER BY f.chapter, f.series_order IS NULL, f.series_order, f.edition LIMIT 1) AS cover
    FROM files GROUP BY id)";

/// SQL: whether a title is one of those asked for: the filter is ?1, the words ?2.
const ASKED: &str =
    "CASE ?1 WHEN 'books' THEN kind = 'book' WHEN 'audiobooks' THEN kind = 'audiobook'
        WHEN 'comics' THEN kind IN ('comic', 'manga') WHEN 'problems' THEN problems > 0
        ELSE 1 END
    AND (?2 = '' OR instr(lower(title), lower(?2)) > 0
        OR instr(lower(coalesce(author, '')), lower(?2)) > 0)";

/// `GET /api/v1/manage/books`.
async fn managed(
    State(pool): State<SqlitePool>,
    Query(asked): Query<Asked>,
) -> Result<Json<Managed>, ApiError> {
    let show = asked.show.map_or("", |show| match show {
        Show::Books => "books",
        Show::Comics => "comics",
        Show::Audiobooks => "audiobooks",
        Show::Problems => "problems",
    });
    let words = asked.q.as_deref().unwrap_or_default().trim().to_owned();
    // One moment for all three: a scan may be writing.
    let mut read = pool.begin().await?;
    let counts: Counts = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT count(*) AS \"all\", count(*) FILTER (WHERE kind = 'book') AS books,
             count(*) FILTER (WHERE kind IN ('comic', 'manga')) AS comics,
             count(*) FILTER (WHERE kind = 'audiobook') AS audiobooks,
             count(*) FILTER (WHERE problems > 0) AS problems
         FROM titles"
    )))
    .fetch_one(&mut *read)
    .await?;
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT count(*) FROM titles WHERE {ASKED}"
    )))
    .bind(show)
    .bind(&words)
    .fetch_one(&mut *read)
    .await?;
    let mut items: Vec<Held> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT id, kind, title, author, size, problems, cover FROM titles
         WHERE {ASKED} ORDER BY {} LIMIT ?3 OFFSET ?4",
        asked.sort.sql()
    )))
    .bind(show)
    .bind(&words)
    .bind(asked.limit.unwrap_or(PAGE).clamp(1, MOST))
    .bind(asked.offset.max(0))
    .fetch_all(&mut *read)
    .await?;
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    let files: Vec<File> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT edition AS id, id AS \"of\", library, rel_path AS path, format, size,
             problem
         FROM files WHERE id IN (SELECT value FROM json_each(?))
         ORDER BY chapter, series_order IS NULL, series_order, rel_path"
    )))
    .bind(serde_json::to_string(&ids)?)
    .fetch_all(&mut *read)
    .await?;
    let mut by_title: HashMap<String, Vec<File>> = HashMap::new();
    for file in files {
        by_title.entry(file.of.clone()).or_default().push(file);
    }
    for item in &mut items {
        item.files = by_title.remove(&item.id).unwrap_or_default();
    }
    Ok(Json(Managed {
        total,
        counts,
        items,
    }))
}

#[cfg(test)]
mod tests;
