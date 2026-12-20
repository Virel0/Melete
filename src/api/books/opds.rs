//! OPDS 2.0 catalogues, for e-readers and reading apps: a start page with the person's shelves
//! (newest, books, comics) and search, and feeds of the editions on each, fifty to a page, each
//! with its cover and its file to download. Only what the person may see is listed, and only
//! what downloads as one file a reader opens (a book's EPUB or PDF, a comic's CBZ or PDF).
//! Links are relative to the feed, so a catalogue works under whatever address the server has.
//! A reader signs in with a reading key ([`super::super::auth::require_reader`]).

use axum::Extension;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::super::ApiError;
use super::super::auth::Reader;

/// OPDS 2.0's media type, for a catalogue's feeds.
const OPDS: &str = "application/opds+json";
/// Editions on one page of a feed.
const PER_PAGE: i64 = 50;
/// The furthest page asked for, so an offset can't overflow.
const LAST_PAGE: u32 = 100_000;

/// SQL: the editions a catalogue lists, for `e` in the library `l`: readable, and one file a
/// reader opens.
const LISTED: &str = "e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
    AND ((l.kind = 'books' AND e.format IN ('epub', 'pdf'))
         OR (l.kind = 'comics' AND e.format IN ('cbz', 'pdf')))";

/// The media type an edition's file downloads as, when it's one a catalogue lists.
pub(super) fn media_type(format: &str) -> Option<&'static str> {
    match format {
        "epub" => Some("application/epub+zip"),
        "pdf" => Some("application/pdf"),
        "cbz" => Some("application/vnd.comicbook+zip"),
        _ => None,
    }
}

/// A JSON answer with OPDS's media type.
fn opds(body: Value) -> Response {
    let mut response = axum::Json(body).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(OPDS));
    response
}

/// A link, as OPDS writes one.
fn link(rel: &str, href: &str, title: Option<&str>) -> Value {
    let mut link = json!({ "rel": rel, "href": href, "type": OPDS });
    if let Some(title) = title {
        link["title"] = json!(title);
    }
    link
}

/// The search link: a feed of what matches `query`.
fn search_link() -> Value {
    json!({ "rel": "search", "href": "publications.json{?query}", "type": OPDS,
            "templated": true })
}

/// `GET /api/v1/books/opds/v2/catalog.json`: the start page, with a shelf for the newest and
/// one for each kind of library the person may see something in.
pub(super) async fn catalog(
    State(pool): State<SqlitePool>,
    Extension(reader): Extension<Reader>,
) -> Result<Response, ApiError> {
    let kinds: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT l.kind FROM book_editions e JOIN libraries l ON l.id = e.library_id
         WHERE {LISTED} AND {}",
        reader.access.edition_sql("e")
    )))
    .fetch_all(&pool)
    .await?;
    let mut navigation = vec![link(
        "http://opds-spec.org/sort/new",
        "publications.json?kind=new",
        Some("Newest"),
    )];
    for (kind, title) in [("books", "Books"), ("comics", "Comics")] {
        if kinds.iter().any(|k| k == kind) {
            navigation.push(link(
                "subsection",
                &format!("publications.json?kind={kind}"),
                Some(title),
            ));
        }
    }
    Ok(opds(json!({
        "metadata": { "title": "Melete" },
        "links": [
            link("self", "catalog.json", None),
            link("start", "catalog.json", None),
            search_link(),
        ],
        "navigation": navigation,
    })))
}

/// `GET /api/v1/books/opds/v2/publications.json`'s options.
#[derive(Deserialize)]
pub(super) struct FeedQuery {
    /// `new` (the default: the most recently added first), `books` or `comics`.
    kind: Option<String>,
    /// Words in a title, a series or an author's name.
    query: Option<String>,
    /// From 1.
    page: Option<u32>,
}

/// One edition, as a feed lists it.
#[derive(sqlx::FromRow)]
struct Listed {
    id: i64,
    library_kind: String,
    format: String,
    title: String,
    isbn: Option<String>,
    language: Option<String>,
    published: Option<String>,
    publisher: Option<String>,
    description: Option<String>,
    series: Option<String>,
    series_order: Option<f64>,
    authors: String,
    /// Whether it has a cover to show.
    covered: bool,
}

/// `GET /api/v1/books/opds/v2/publications.json`: a shelf, or what a search found, a page at a
/// time.
pub(super) async fn publications(
    State(pool): State<SqlitePool>,
    Extension(reader): Extension<Reader>,
    Query(asked): Query<FeedQuery>,
) -> Result<Response, ApiError> {
    let kind = asked.kind.as_deref().unwrap_or("new");
    let (library_kind, title, order) = match kind {
        "new" => (None, "Newest", "e.id DESC"),
        "books" => (Some("books"), "Books", BY_SERIES),
        "comics" => (Some("comics"), "Comics", BY_SERIES),
        _ => return Err(super::super::bad_request("kind is new, books or comics")),
    };
    let query = asked
        .query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty());
    let page = asked.page.unwrap_or(1).clamp(1, LAST_PAGE);
    let pattern = query.map(like);
    let filter = format!(
        "FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE {LISTED} AND {}
           AND (?1 IS NULL OR l.kind = ?1)
           AND (?2 IS NULL OR e.title LIKE ?2 ESCAPE '\\' OR s.name LIKE ?2 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM book_credits c JOIN book_people p ON p.id = c.person_id
                           WHERE c.edition_id = e.id AND p.name LIKE ?2 ESCAPE '\\'))",
        reader.access.edition_sql("e")
    );
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {filter}")))
        .bind(library_kind)
        .bind(&pattern)
        .fetch_one(&pool)
        .await?;
    let rows: Vec<Listed> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, l.kind AS library_kind, e.format, e.title, e.isbn, e.language,
             e.published, e.publisher, e.description, s.name AS series, w.series_order,
             e.cover IS NOT NULL AS covered,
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
    .fetch_all(&pool)
    .await?;
    let listed = rows
        .into_iter()
        .map(publication)
        .collect::<Result<Vec<_>, ApiError>>()?;
    let title = match query {
        Some(query) => format!("Found for “{query}”"),
        None => title.to_owned(),
    };
    let href = |page: u32| feed_href(kind, query, page);
    let last = u32::try_from((total + PER_PAGE - 1) / PER_PAGE)
        .unwrap_or(LAST_PAGE)
        .clamp(1, LAST_PAGE);
    let mut links = vec![
        link("self", &href(page), None),
        link("start", "catalog.json", None),
        link("first", &href(1), None),
        link("last", &href(last), None),
        search_link(),
    ];
    if page > 1 {
        links.push(link("previous", &href((page - 1).min(last)), None));
    }
    if page < last {
        links.push(link("next", &href(page + 1), None));
    }
    Ok(opds(json!({
        "metadata": {
            "title": title,
            "numberOfItems": total,
            "itemsPerPage": PER_PAGE,
            "currentPage": page,
        },
        "links": links,
        "publications": listed,
    })))
}

/// A shelf's order: by series, or the title for an edition in none, then its place in it.
const BY_SERIES: &str = "coalesce(s.name, e.title) COLLATE NOCASE, w.series_order,
    e.title COLLATE NOCASE, e.id";

/// A LIKE pattern for `text` anywhere, its own `%`, `_` and `\` taken as they are.
fn like(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// A feed's page, relative to the feed.
fn feed_href(kind: &str, query: Option<&str>, page: u32) -> String {
    let mut href = format!("publications.json?kind={kind}");
    if let Some(query) = query {
        href.push_str("&query=");
        href.push_str(&encoded(query));
    }
    if page > 1 {
        href.push_str(&format!("&page={page}"));
    }
    href
}

/// `text` percent-encoded, every byte but letters, digits and `-._~` (RFC 3986's unreserved).
pub(super) fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// An edition as OPDS lists it: what it is, its file, and its cover.
#[derive(Serialize)]
struct Publication {
    metadata: Value,
    links: Vec<Value>,
    images: Vec<Value>,
}

fn publication(row: Listed) -> Result<Publication, ApiError> {
    let authors: Vec<String> = serde_json::from_str(&row.authors)?;
    let comic = row.library_kind == "comics";
    let mut metadata = json!({
        "@type": if comic { "http://schema.org/ComicIssue" } else { "http://schema.org/Book" },
        "title": row.title,
    });
    let fields = [
        (
            "identifier",
            row.isbn.map(|isbn| format!("urn:isbn:{isbn}")),
        ),
        ("language", row.language),
        ("published", row.published),
        ("description", row.description),
    ];
    for (name, value) in fields {
        if let Some(value) = value {
            metadata[name] = json!(value);
        }
    }
    if !authors.is_empty() {
        metadata["author"] = json!(
            authors
                .iter()
                .map(|a| json!({ "name": a }))
                .collect::<Vec<_>>()
        );
    }
    if let Some(publisher) = row.publisher {
        metadata["publisher"] = json!({ "name": publisher });
    }
    if let Some(series) = row.series {
        let mut member = json!({ "name": series });
        if let Some(position) = row.series_order {
            member["position"] = json!(position);
        }
        metadata["belongsTo"] = json!({ "series": [member] });
    }
    let media_type = media_type(&row.format).unwrap_or("application/octet-stream");
    Ok(Publication {
        metadata,
        links: vec![json!({
            "rel": "http://opds-spec.org/acquisition",
            "href": format!("../editions/{}/download", row.id),
            "type": media_type,
        })],
        images: row
            .covered
            .then(|| {
                json!({ "href": format!("../editions/{}/cover.jpg", row.id),
                             "type": "image/jpeg" })
            })
            .into_iter()
            .collect(),
    })
}

#[cfg(test)]
mod tests;
