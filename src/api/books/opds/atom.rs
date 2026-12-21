//! OPDS 1.2 catalogues, the Atom feeds many e-readers still speak alone (and the one OPDS-PSE
//! is defined for): the same shelves, search and files as the 2.0 catalogues, at
//! `/api/v1/books/opds/v1.2/`, with search described by an OpenSearch document and offered as a
//! template too. A comic's pages are also offered one at a time (OPDS-PSE), with the person's
//! last page read, so folders of images are listed here as well.

use std::fmt::Write;

use axum::Extension;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use quick_xml::escape::escape;
use sqlx::SqlitePool;

use super::super::super::ApiError;
use super::super::super::auth::Reader;
use super::media_type;
use super::shelf::{self, FeedQuery, Listed, PER_PAGE};

/// The media types of a navigation feed, an acquisition feed and a search description.
const NAVIGATION: &str = "application/atom+xml;profile=opds-catalog;kind=navigation";
const ACQUISITION: &str = "application/atom+xml;profile=opds-catalog;kind=acquisition";
const OPENSEARCH: &str = "application/opensearchdescription+xml";

/// A feed's opening, up to its links.
const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog" xmlns:dc="http://purl.org/dc/terms/" xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/" xmlns:pse="http://vaemendis.net/opds-pse/ns">
"#;

/// An answer of `media_type`.
fn xml(media_type: &'static str, body: String) -> Response {
    let mut response = body.into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
    response
}

/// A link element.
fn link(out: &mut String, rel: &str, href: &str, media_type: &str) {
    let _ = writeln!(
        out,
        r#"  <link rel="{}" href="{}" type="{}"/>"#,
        escape(rel),
        escape(href),
        escape(media_type)
    );
}

/// The links every feed has: the start, and search (described, and as a template).
fn common_links(out: &mut String) {
    link(out, "start", "catalog.xml", NAVIGATION);
    link(out, "search", "search.xml", OPENSEARCH);
    link(
        out,
        "search",
        "publications.xml?query={searchTerms}",
        ACQUISITION,
    );
}

/// The time now, as Atom writes one.
async fn now(pool: &SqlitePool) -> Result<String, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')")
            .fetch_one(pool)
            .await?,
    )
}

/// `GET /api/v1/books/opds/v1.2/catalog.xml`: the start page, a shelf for the newest and one
/// for each kind of library the person may see something in.
pub(in crate::api::books) async fn catalog_xml(
    State(pool): State<SqlitePool>,
    Extension(reader): Extension<Reader>,
) -> Result<Response, ApiError> {
    let kinds = shelf::kinds(&pool, &reader.access, true).await?;
    let updated = now(&pool).await?;
    let mut out = String::from(FEED);
    let _ = writeln!(
        out,
        "  <id>urn:melete:opds:catalog</id>\n  <title>Melete</title>\n  <updated>{updated}</updated>"
    );
    link(&mut out, "self", "catalog.xml", NAVIGATION);
    common_links(&mut out);
    let mut shelves = vec![("new", "Newest", "The most recently added")];
    for (kind, title, about) in [
        ("books", "Books", "Books, by series and title"),
        ("comics", "Comics", "Comics, by series and title"),
    ] {
        if kinds.iter().any(|k| k == kind) {
            shelves.push((kind, title, about));
        }
    }
    for (kind, title, about) in shelves {
        let rel = if kind == "new" {
            "http://opds-spec.org/sort/new"
        } else {
            "subsection"
        };
        let _ = writeln!(
            out,
            "  <entry>\n    <title>{title}</title>\n    <id>urn:melete:opds:{kind}</id>\n    \
             <updated>{updated}</updated>\n    <content type=\"text\">{about}</content>"
        );
        let _ = writeln!(
            out,
            r#"    <link rel="{rel}" href="publications.xml?kind={kind}" type="{ACQUISITION}"/>"#
        );
        out.push_str("  </entry>\n");
    }
    out.push_str("</feed>\n");
    Ok(xml(NAVIGATION, out))
}

/// `GET /api/v1/books/opds/v1.2/publications.xml`: a shelf, or what a search found, a page at
/// a time.
pub(in crate::api::books) async fn publications_xml(
    State(pool): State<SqlitePool>,
    Extension(reader): Extension<Reader>,
    Query(asked): Query<FeedQuery>,
) -> Result<Response, ApiError> {
    let shelf = shelf::shelf(&pool, &reader, asked, true).await?;
    let updated = now(&pool).await?;
    let href = |page: u32| shelf.href("publications.xml", page);
    let mut out = String::from(FEED);
    let _ = writeln!(
        out,
        "  <id>urn:melete:opds:{}</id>\n  <title>{}</title>\n  <updated>{updated}</updated>",
        escape(href(shelf.page).as_str()),
        escape(shelf.title.as_str())
    );
    let _ = writeln!(
        out,
        "  <opensearch:totalResults>{}</opensearch:totalResults>\n  \
         <opensearch:itemsPerPage>{PER_PAGE}</opensearch:itemsPerPage>\n  \
         <opensearch:startIndex>{}</opensearch:startIndex>",
        shelf.total,
        i64::from(shelf.page - 1) * PER_PAGE + 1
    );
    link(&mut out, "self", &href(shelf.page), ACQUISITION);
    common_links(&mut out);
    link(&mut out, "first", &href(1), ACQUISITION);
    link(&mut out, "last", &href(shelf.last), ACQUISITION);
    let (previous, next) = shelf.previous_and_next();
    if let Some(previous) = previous {
        link(&mut out, "previous", &href(previous), ACQUISITION);
    }
    if let Some(next) = next {
        link(&mut out, "next", &href(next), ACQUISITION);
    }
    for row in shelf.rows {
        entry(&mut out, row)?;
    }
    out.push_str("</feed>\n");
    Ok(xml(ACQUISITION, out))
}

/// An edition's entry: what it is, its file, and its cover.
fn entry(out: &mut String, row: Listed) -> Result<(), ApiError> {
    let authors: Vec<String> = serde_json::from_str(&row.authors)?;
    let id = match &row.isbn {
        Some(isbn) => format!("urn:isbn:{isbn}"),
        None => format!("urn:melete:edition:{}", row.id),
    };
    let _ = writeln!(
        out,
        "  <entry>\n    <title>{}</title>\n    <id>{id}</id>\n    <updated>{}</updated>",
        escape(row.title.as_str()),
        row.updated
    );
    for author in &authors {
        let _ = writeln!(
            out,
            "    <author><name>{}</name></author>",
            escape(author.as_str())
        );
    }
    let fields = [
        ("dc:language", row.language),
        ("dc:issued", row.published),
        ("dc:publisher", row.publisher),
    ];
    for (name, value) in fields {
        if let Some(value) = value {
            let _ = writeln!(out, "    <{name}>{}</{name}>", escape(value.as_str()));
        }
    }
    if let Some(series) = &row.series {
        let place = row
            .series_order
            .map(|n| format!(", {n}"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            r#"    <category term="{0}" label="{0}{1}"/>"#,
            escape(series.as_str()),
            escape(place.as_str())
        );
    }
    if let Some(description) = &row.description {
        let _ = writeln!(
            out,
            r#"    <summary type="text">{}</summary>"#,
            escape(description.as_str())
        );
    }
    let base = format!("../editions/{}", row.id);
    // A folder of images has no one file to download; its pages are streamed.
    if let Some(file) = media_type(&row.format) {
        let download = format!("{base}/download");
        link(out, "http://opds-spec.org/acquisition", &download, file);
    }
    if let Some(count) = row.streamable {
        stream_link(out, &base, count, row.last_read.zip(row.last_read_at));
    }
    if row.covered {
        let cover = format!("{base}/cover.jpg");
        link(out, "http://opds-spec.org/image", &cover, "image/jpeg");
        link(
            out,
            "http://opds-spec.org/image/thumbnail",
            &cover,
            "image/jpeg",
        );
    }
    out.push_str("  </entry>\n");
    Ok(())
}

/// A comic's OPDS-PSE link: its `count` pages one at a time, at the width the reader asks, with
/// the person's last page read (from 1) and when, if they've read it.
fn stream_link(out: &mut String, base: &str, count: i64, last: Option<(i64, String)>) {
    let _ = write!(
        out,
        r#"    <link rel="http://vaemendis.net/opds-pse/stream" type="image/jpeg" href="{base}/pages/{{pageNumber}}?width={{maxWidth}}" pse:count="{count}""#
    );
    if let Some((page, at)) = last {
        let _ = write!(out, r#" pse:lastRead="{page}" pse:lastReadDate="{at}""#);
    }
    out.push_str("/>\n");
}

/// `GET /api/v1/books/opds/v1.2/search.xml`: how to search, as OpenSearch describes it.
pub(in crate::api::books) async fn search_xml() -> Response {
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
  <ShortName>Melete</ShortName>
  <Description>Search titles, series and authors</Description>
  <InputEncoding>UTF-8</InputEncoding>
  <OutputEncoding>UTF-8</OutputEncoding>
  <Url type="{ACQUISITION}" template="publications.xml?query={{searchTerms}}"/>
</OpenSearchDescription>
"#
    );
    xml(OPENSEARCH, body)
}
