//! A book's text for the reader apps: its manifest in the Readium WebPub shape (the EPUB
//! profile), each chapter as blocks (headings, paragraphs, images and breaks, nothing else from
//! the markup), and the book's own images drawn as JPEGs. Chapters and images are read from the
//! EPUB in the library on each request through the capped archive and XML readers; a
//! copy-protected book is never opened, whatever the scan found.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;
use serde_json::json;
use tokio::sync::Semaphore;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::draw::{drawn, fit};
use super::source::drawable;
use super::{Asked, Edition, Link, Pages, bounds, edition, not_found};
use crate::books::archive::Archive;
use crate::books::blocks::{self, Block};
use crate::books::contents::{self, Layout};
use crate::books::epub::MOST_XML;
use crate::library::books::MOST_PAGE_BYTES;

/// The widest a book's image is served by default.
const IMAGE_WIDTH: u32 = 1400;
/// Bytes of an image read for its size, before reading it whole.
const HEAD_BYTES: u64 = 256 << 10;
/// A chapter's title when it has none: what comes before the book's first chapter.
const UNTITLED: &str = "Front matter";
/// Most blocks a chapter is served with: past it, the rest is cut.
const MOST_BLOCKS: usize = 20_000;
/// Most bytes of text a chapter is served with: past it, the rest is cut.
const MOST_TEXT: usize = 8 << 20;
/// Chapters read from books at once: more wait their turn.
pub(super) static READING: Semaphore = Semaphore::const_new(4);

/// A book's WebPub manifest, in the shape the reader app decodes.
#[derive(Debug, Serialize)]
pub(super) struct BookManifest {
    #[serde(rename = "@context")]
    context: &'static str,
    metadata: BookMetadata,
    links: Vec<Link>,
    #[serde(rename = "readingOrder")]
    reading_order: Vec<Resource>,
    toc: Vec<TocEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BookMetadata {
    #[serde(rename = "@type")]
    kind: &'static str,
    conforms_to: &'static str,
    title: String,
    /// Its first author.
    author: Option<String>,
    authors: Vec<String>,
    series: Option<String>,
    position: Option<i64>,
    number: Option<String>,
    published: Option<i64>,
    language: Option<String>,
    reading_progression: &'static str,
    /// Its words, all chapters together.
    words: i64,
    number_of_chapters: usize,
}

#[derive(Debug, Serialize)]
struct Resource {
    href: String,
    #[serde(rename = "type")]
    media_type: &'static str,
    title: String,
}

#[derive(Debug, Serialize)]
struct TocEntry {
    href: String,
    title: String,
    words: i64,
    images: i64,
}

/// A chapter's file name: `chapters/c000.json` for the first.
pub(super) fn chapter_file(number: usize) -> String {
    format!("chapters/c{number:03}.json")
}

/// An image's file name: `images/i000.jpg` for the first the book lists.
fn image_file(number: usize) -> String {
    format!("images/i{number:03}.jpg")
}

/// The number in `file` when it's exactly `prefix`, three or more digits and `suffix`, as
/// [`chapter_file`] and [`image_file`] write it (so each is cached under one name).
fn numbered(file: &str, prefix: &str, suffix: &str, write: fn(usize) -> String) -> Option<usize> {
    let digits = file.strip_prefix(prefix)?.strip_suffix(suffix)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse().ok()?;
    let written = write(number);
    (written.split_once('/')?.1 == file).then_some(number)
}

/// The chapter number `href` (`chapters/c000.json`, as the manifest names it) gives.
pub(super) fn chapter_number(href: &str) -> Option<usize> {
    numbered(href.strip_prefix("chapters/")?, "c", ".json", chapter_file)
}

/// The manifest of `edition`, a book: its chapters as the scan found them. A 404 for a book
/// read before chapters were.
pub(super) async fn manifest(
    state: &Pages,
    edition: Edition,
    alternates: Vec<Link>,
) -> Result<Response, ApiError> {
    let chapters: Vec<(Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT title, words, images FROM book_chapters WHERE edition_id = ? ORDER BY number",
    )
    .bind(edition.id)
    .fetch_all(&state.pool)
    .await?;
    if chapters.is_empty() {
        return Err(not_found());
    }
    let authors: Vec<String> = sqlx::query_scalar(
        "SELECT p.name FROM book_credits c JOIN book_people p ON p.id = c.person_id
         WHERE c.edition_id = ? AND c.role = 'author' ORDER BY c.position",
    )
    .bind(edition.id)
    .fetch_all(&state.pool)
    .await?;
    let mut toc = Vec::with_capacity(chapters.len());
    let mut reading_order = Vec::with_capacity(chapters.len());
    for (number, (title, words, images)) in chapters.into_iter().enumerate() {
        let title = title.unwrap_or_else(|| UNTITLED.to_owned());
        reading_order.push(Resource {
            href: chapter_file(number),
            media_type: "application/json",
            title: title.clone(),
        });
        toc.push(TocEntry {
            href: chapter_file(number),
            title,
            words,
            images,
        });
    }
    let mut links = vec![Link {
        rel: "self",
        href: "manifest.json".into(),
        media_type: "application/webpub+json",
    }];
    if edition.cover.is_some() {
        links.push(Link {
            rel: "cover",
            href: "cover.jpg".into(),
            media_type: "image/jpeg",
        });
    }
    links.extend(alternates);
    Ok(Json(BookManifest {
        context: "https://readium.org/webpub-manifest/context.jsonld",
        metadata: BookMetadata {
            kind: "http://schema.org/Book",
            conforms_to: "https://readium.org/webpub-manifest/profiles/epub",
            title: edition.title,
            author: authors.first().cloned(),
            authors,
            series: edition.series,
            position: edition
                .series_order
                .filter(|n| n.fract() == 0.0 && n.abs() < 1e12)
                .map(|n| n as i64),
            number: edition.series_number,
            published: edition
                .published
                .as_deref()
                .and_then(|p| p.get(..4))
                .and_then(|y| y.parse().ok()),
            language: edition.language,
            reading_progression: match edition.reading_direction.as_deref() {
                Some("rtl") => "rtl",
                _ => "ltr",
            },
            words: toc.iter().map(|c| c.words).sum(),
            number_of_chapters: toc.len(),
        },
        links,
        reading_order,
        toc,
    })
    .into_response())
}

/// The book `id` the person may read, or a 404.
pub(super) async fn book(
    state: &Pages,
    current: &CurrentUser,
    id: i64,
) -> Result<Edition, ApiError> {
    match edition(&state.pool, current, id).await? {
        Some(edition) if edition.format == "epub" => Ok(edition),
        _ => Err(not_found()),
    }
}

/// Runs `read` on the book's file on a thread of its own, within the library's time limit: a
/// 503 while the library isn't responding, a 404 when the book can't be read.
pub(super) async fn reading<T: Send + 'static>(
    edition: &Edition,
    read: impl FnOnce(PathBuf) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let root = PathBuf::from(&edition.root);
    let path = root.join(&edition.rel_path);
    match crate::library::health::within(&root, crate::library::health::LIMIT, move || read(path))
        .await
    {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(err)) => {
            tracing::warn!(error = format!("{err:#}"), "could not read a book");
            Err(not_found())
        }
        Err(_) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "the library isn't responding",
        )),
    }
}

/// `GET /api/v1/books/editions/{id}/chapters/{file}`: a chapter (`c000.json`…) as blocks.
pub(in crate::api::books) async fn chapter(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
) -> Result<Response, ApiError> {
    let edition = book(&state, &current, id).await?;
    let number = numbered(&file, "c", ".json", chapter_file)
        .and_then(|n| i64::try_from(n).ok())
        .ok_or_else(not_found)?;
    let row: Option<(Option<String>, String)> = sqlx::query_as(
        "SELECT title, parts FROM book_chapters WHERE edition_id = ? AND number = ?",
    )
    .bind(id)
    .bind(number)
    .fetch_optional(&state.pool)
    .await?;
    let (title, parts) = row.ok_or_else(not_found)?;
    let parts: Vec<String> = serde_json::from_str(&parts)?;
    let (blocks, cut) = {
        let _turn = READING
            .acquire()
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "shutting down"))?;
        reading(&edition, move |path| read_chapter(&path, &parts)).await?
    };
    Ok((
        [(header::CACHE_CONTROL, "private, max-age=3600")],
        Json(json!({
            "title": title.unwrap_or_else(|| UNTITLED.to_owned()),
            "blocks": blocks,
            "cut": cut,
        })),
    )
        .into_response())
}

/// One block of a chapter in the apps' shape: what a block doesn't have is null.
#[derive(Debug, Serialize)]
pub(super) struct Served {
    pub t: &'static str,
    x: Option<String>,
    pub src: Option<String>,
    pub w: Option<u32>,
    pub h: Option<u32>,
}

impl Served {
    fn text(t: &'static str, x: Option<String>) -> Self {
        Self {
            t,
            x,
            src: None,
            w: None,
            h: None,
        }
    }
}

/// Whether `err` is the archive giving out, which ends the reading rather than one image.
fn gave_out(err: &anyhow::Error) -> bool {
    format!("{err:#}").contains("unpacks to more")
}

/// The blocks of the documents `parts` of the book at `path` (see [`read_blocks`]).
fn read_chapter(path: &Path, parts: &[String]) -> anyhow::Result<(Vec<Served>, bool)> {
    let (mut archive, layout) = contents::open(path)?;
    read_blocks(&mut archive, &layout, parts)
}

/// The blocks of the documents `parts` of an open book, and whether they were cut at
/// [`MOST_BLOCKS`] or [`MOST_TEXT`]: an image as the address it's served at with the size it's
/// served at by default, and left out when the book doesn't list it, doesn't hold it, or it
/// can't be drawn.
pub(super) fn read_blocks(
    archive: &mut Archive,
    layout: &Layout,
    parts: &[String],
) -> anyhow::Result<(Vec<Served>, bool)> {
    let mut out = Vec::new();
    let mut text = 0usize;
    for part in parts {
        let xhtml = crate::books::xml::text(&archive.read(part, MOST_XML)?);
        for block in blocks::blocks(&xhtml, part)? {
            if out.len() >= MOST_BLOCKS || text > MOST_TEXT {
                return Ok((out, true));
            }
            out.push(match block {
                Block::Heading(x) => {
                    text += x.len();
                    Served::text("h", Some(x))
                }
                Block::Paragraph(x) => {
                    text += x.len();
                    Served::text("p", Some(x))
                }
                Block::Break => Served::text("break", None),
                Block::Image(name) => {
                    let Some(index) = layout.image(&name) else {
                        continue;
                    };
                    let mut head = match archive.read_start(&name, HEAD_BYTES) {
                        Ok(head) => head,
                        Err(err) if gave_out(&err) => return Err(err),
                        Err(_) => continue,
                    };
                    if imagesize::blob_size(&head).is_err() {
                        head = match archive.read(&name, MOST_PAGE_BYTES) {
                            Ok(whole) => whole,
                            Err(err) if gave_out(&err) => return Err(err),
                            Err(_) => continue,
                        };
                    }
                    let Some((width, height)) = drawable(&head) else {
                        continue;
                    };
                    let (w, h) = fit(width, height, IMAGE_WIDTH, u32::MAX);
                    Served {
                        t: "img",
                        x: None,
                        src: Some(image_file(index)),
                        w: Some(w),
                        h: Some(h),
                    }
                }
            });
        }
    }
    Ok((out, false))
}

/// `GET /api/v1/books/editions/{id}/images/{file}`: one of the book's images (`i000.jpg`…, by
/// its place in the book's list) as a JPEG, by default at most [`IMAGE_WIDTH`] wide.
pub(in crate::api::books) async fn image(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
    Query(asked): Query<Asked>,
) -> Result<Response, ApiError> {
    let edition = book(&state, &current, id).await?;
    let number = numbered(&file, "i", ".jpg", image_file).ok_or_else(not_found)?;
    // Its place among as many images as a book can list, and the cache's name from that, so
    // no request text reaches a path.
    let number = (0..crate::books::contents::MOST_ITEMS)
        .nth(number)
        .ok_or_else(not_found)?;
    let file = format!("i{number:03}.jpg");
    let most = match (asked.width, asked.height) {
        (None, None) => (IMAGE_WIDTH, u32::MAX),
        _ => bounds(&asked, 1, 1),
    };
    let name = async {
        reading(&edition, move |path| {
            Ok(contents::open(&path)?.1.images.get(number).cloned())
        })
        .await
    };
    drawn(&state, &edition, &file, most, name).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_have_one_name_each() {
        assert_eq!(numbered("c000.json", "c", ".json", chapter_file), Some(0));
        assert_eq!(numbered("c012.json", "c", ".json", chapter_file), Some(12));
        assert_eq!(
            numbered("c1234.json", "c", ".json", chapter_file),
            Some(1234)
        );
        assert_eq!(numbered("i007.jpg", "i", ".jpg", image_file), Some(7));
        for bad in [
            "c0.json",
            "c0001.json",
            "c+01.json",
            "c.json",
            "c001.jpg",
            "x001.json",
        ] {
            assert_eq!(numbered(bad, "c", ".json", chapter_file), None, "{bad}");
        }
    }
}
