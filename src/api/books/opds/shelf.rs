//! What a catalogue's feed lists, whichever version of OPDS it's written in: the editions on a
//! shelf (the newest, books or comics) or that a search finds, among those the person may see,
//! a page at a time. A feed that streams comics' pages (OPDS-PSE) also lists folders of images.

use serde::Deserialize;
use sqlx::SqlitePool;

use super::super::super::ApiError;
use super::super::super::auth::Reader;
use crate::access::Access;

/// Editions on one page of a feed.
pub(super) const PER_PAGE: i64 = 50;
/// The furthest page asked for, so an offset can't overflow.
const LAST_PAGE: u32 = 100_000;

/// SQL: the editions a catalogue lists, for `e` in the library `l`: readable, and one file a
/// reader opens.
const LISTED: &str = "e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
    AND ((l.kind = 'books' AND e.format IN ('epub', 'pdf'))
         OR (l.kind = 'comics' AND e.format IN ('cbz', 'cbr', 'cb7', 'pdf')))";
/// SQL: a comic's folder of images, readable, once every page has its size, so its pages can
/// be streamed.
const FOLDER: &str = "e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
    AND l.kind = 'comics' AND e.format = 'images'
    AND EXISTS (SELECT 1 FROM book_pages g WHERE g.edition_id = e.id)
    AND NOT EXISTS (SELECT 1 FROM book_pages g WHERE g.edition_id = e.id AND g.width IS NULL)";

/// SQL: what a feed lists: [`LISTED`], and when it streams pages a [`FOLDER`] too.
fn listed(streamed: bool) -> String {
    if streamed {
        format!("(({LISTED}) OR ({FOLDER}))")
    } else {
        format!("({LISTED})")
    }
}

/// A shelf's order: by series, or the title for an edition in none, then its place in it.
const BY_SERIES: &str = "coalesce(s.name, e.title) COLLATE NOCASE, w.chapter,
    w.series_order, e.title COLLATE NOCASE, e.id";

/// A feed's options.
#[derive(Deserialize)]
pub(in crate::api::books) struct FeedQuery {
    /// `new` (the default: the most recently added first), `books` or `comics`.
    kind: Option<String>,
    /// Words in a title, a series or an author's name.
    query: Option<String>,
    /// From 1.
    page: Option<u32>,
}

/// One edition, as a feed lists it.
#[derive(sqlx::FromRow)]
pub(super) struct Listed {
    pub id: i64,
    pub library_kind: String,
    pub format: String,
    pub title: String,
    pub isbn: Option<String>,
    pub language: Option<String>,
    pub published: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub series: Option<String>,
    pub series_order: Option<f64>,
    /// Its authors, in order, as a JSON array.
    pub authors: String,
    /// Whether it has a cover to show.
    pub covered: bool,
    /// When its file last changed, as Atom writes a time.
    pub updated: String,
    /// A comic's pages, when every one has its size (so each can be streamed).
    pub streamable: Option<i64>,
    /// The person's place in it as a page from 1, and when it was kept, as Atom writes a time.
    pub last_read: Option<i64>,
    pub last_read_at: Option<String>,
}

/// A page of a shelf, or of what a search found.
pub(super) struct Shelf {
    /// `new`, `books` or `comics`.
    pub kind: &'static str,
    pub title: String,
    pub query: Option<String>,
    /// From 1, and the last (1 when there's nothing).
    pub page: u32,
    pub last: u32,
    /// Editions on every page.
    pub total: i64,
    pub rows: Vec<Listed>,
}

impl Shelf {
    /// The href of this shelf's page `page`, in the feed named `feed`, relative to it.
    pub(super) fn href(&self, feed: &str, page: u32) -> String {
        let mut href = format!("{feed}?kind={}", self.kind);
        if let Some(query) = &self.query {
            href.push_str("&query=");
            href.push_str(&super::encoded(query));
        }
        if page > 1 {
            href.push_str(&format!("&page={page}"));
        }
        href
    }

    /// The pages before and after this one, when there are such pages.
    pub(super) fn previous_and_next(&self) -> (Option<u32>, Option<u32>) {
        let page = self.page;
        (
            (page > 1).then(|| (page - 1).min(self.last)),
            (page < self.last).then_some(page + 1),
        )
    }
}

/// The kinds of library (`books`, `comics`) someone with `access` has something listed in, by a
/// feed that streams pages or not.
pub(super) async fn kinds(
    pool: &SqlitePool,
    access: &Access,
    streamed: bool,
) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT l.kind FROM book_editions e JOIN libraries l ON l.id = e.library_id
         WHERE {} AND {}",
        listed(streamed),
        access.edition_sql("e")
    )))
    .fetch_all(pool)
    .await?)
}

/// The page `asked` names of a shelf or a search, for `reader`, by a feed that streams pages or
/// not.
///
/// # Errors
/// 400 for a kind that isn't `new`, `books` or `comics`.
pub(super) async fn shelf(
    pool: &SqlitePool,
    reader: &Reader,
    asked: FeedQuery,
    streamed: bool,
) -> Result<Shelf, ApiError> {
    let (kind, library_kind, title, order) = match asked.kind.as_deref().unwrap_or("new") {
        "new" => ("new", None, "Newest", "e.id DESC"),
        "books" => ("books", Some("books"), "Books", BY_SERIES),
        "comics" => ("comics", Some("comics"), "Comics", BY_SERIES),
        _ => {
            return Err(super::super::super::bad_request(
                "kind is new, books or comics",
            ));
        }
    };
    let query = asked
        .query
        .map(|q| q.trim().to_owned())
        .filter(|q| !q.is_empty());
    let page = asked.page.unwrap_or(1).clamp(1, LAST_PAGE);
    let pattern = query.as_deref().map(like);
    let filter = format!(
        "FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         LEFT JOIN book_progress b ON b.edition_id = e.id AND b.user_id = ?5
         WHERE {} AND {}
           AND (?1 IS NULL OR l.kind = ?1)
           AND (?2 IS NULL OR e.title LIKE ?2 ESCAPE '\\' OR s.name LIKE ?2 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM book_credits c JOIN book_people p ON p.id = c.person_id
                           WHERE c.edition_id = e.id AND p.name LIKE ?2 ESCAPE '\\'))",
        listed(streamed),
        reader.access.edition_sql("e")
    );
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {filter}")))
        .bind(library_kind)
        .bind(&pattern)
        .bind(PER_PAGE)
        .bind(0)
        .bind(reader.user.id)
        .fetch_one(pool)
        .await?;
    let rows: Vec<Listed> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, l.kind AS library_kind, e.format, e.title, e.isbn, e.language,
             e.published, e.publisher, e.description, s.name AS series,
             iif(w.chapter, NULL, w.series_order) AS series_order,
             e.cover IS NOT NULL AS covered,
             strftime('%Y-%m-%dT%H:%M:%SZ', e.modified_at, 'unixepoch') AS updated,
             CASE WHEN l.kind = 'comics' AND NOT EXISTS (SELECT 1 FROM book_pages g
                      WHERE g.edition_id = e.id AND g.width IS NULL)
                  THEN (SELECT nullif(count(*), 0) FROM book_pages g WHERE g.edition_id = e.id)
             END AS streamable,
             CASE WHEN b.href GLOB 'p[0-9][0-9][0-9]*.jpg'
                  THEN CAST(substr(b.href, 2, length(b.href) - 5) AS INTEGER) + 1 END
                 AS last_read,
             CASE WHEN b.href GLOB 'p[0-9][0-9][0-9]*.jpg'
                  THEN strftime('%Y-%m-%dT%H:%M:%SZ', b.updated_at / 1000, 'unixepoch') END
                 AS last_read_at,
             (SELECT json_group_array(name) FROM (SELECT p.name FROM book_credits c
                  JOIN book_people p ON p.id = c.person_id
                  WHERE c.edition_id = e.id AND c.role = 'author' ORDER BY c.position))
                 AS authors
         {filter}
         ORDER BY {order}
         LIMIT ?3 OFFSET ?4"
    )))
    .bind(library_kind)
    .bind(&pattern)
    .bind(PER_PAGE)
    .bind(i64::from(page - 1) * PER_PAGE)
    .bind(reader.user.id)
    .fetch_all(pool)
    .await?;
    let last = u32::try_from((total + PER_PAGE - 1) / PER_PAGE)
        .unwrap_or(LAST_PAGE)
        .clamp(1, LAST_PAGE);
    Ok(Shelf {
        kind,
        title: match &query {
            Some(query) => format!("Found for “{query}”"),
            None => title.to_owned(),
        },
        query,
        page,
        last,
        total,
        rows,
    })
}

/// A LIKE pattern for `text` anywhere, its own `%`, `_` and `\` taken as they are.
fn like(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}
