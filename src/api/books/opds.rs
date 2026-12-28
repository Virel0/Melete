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
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::super::ApiError;
use super::super::auth::Reader;
use shelf::FeedQuery;
use shelf::{Listed, PER_PAGE};

mod atom;
mod shelf;
pub(super) use atom::{catalog_xml, publications_xml, search_xml};

/// OPDS 2.0's media type, for a catalogue's feeds.
const OPDS: &str = "application/opds+json";
/// The media type an edition's file downloads as, when it's one a catalogue lists.
pub(super) fn media_type(format: &str) -> Option<&'static str> {
    match format {
        "epub" => Some("application/epub+zip"),
        "pdf" => Some("application/pdf"),
        "cbz" => Some("application/vnd.comicbook+zip"),
        "cbr" => Some("application/vnd.comicbook-rar"),
        "cb7" => Some("application/x-cb7"),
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
    let kinds = shelf::kinds(&pool, &reader.access, false).await?;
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

/// `GET /api/v1/books/opds/v2/publications.json`: a shelf, or what a search found, a page at a
/// time.
pub(super) async fn publications(
    State(pool): State<SqlitePool>,
    Extension(reader): Extension<Reader>,
    Query(asked): Query<FeedQuery>,
) -> Result<Response, ApiError> {
    let shelf = shelf::shelf(&pool, &reader, asked, false).await?;
    let href = |page: u32| shelf.href("publications.json", page);
    let mut links = vec![
        link("self", &href(shelf.page), None),
        link("start", "catalog.json", None),
        link("first", &href(1), None),
        link("last", &href(shelf.last), None),
        search_link(),
    ];
    let (previous, next) = shelf.previous_and_next();
    if let Some(previous) = previous {
        links.push(link("previous", &href(previous), None));
    }
    if let Some(next) = next {
        links.push(link("next", &href(next), None));
    }
    let listed = shelf
        .rows
        .into_iter()
        .map(publication)
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(opds(json!({
        "metadata": {
            "title": shelf.title,
            "numberOfItems": shelf.total,
            "itemsPerPage": PER_PAGE,
            "currentPage": shelf.page,
        },
        "links": links,
        "publications": listed,
    })))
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
