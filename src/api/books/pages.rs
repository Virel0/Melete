//! A comic's pages for the reader apps: its manifest in the Readium Divina shape (each page's
//! size, which way it reads, its chapters) and its pages and cover as JPEGs sized for the
//! device, made once by ffmpeg and cached in Melete's own data. Pages are read from the archive
//! or folder in the library, never unpacked to disk there, and only for editions the person may
//! see. The cache is kept small (see [`cache`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use super::super::ApiError;
use super::super::auth::CurrentUser;

mod aloud;
mod art;
mod cache;
mod draw;
mod finished;
mod listen;
mod marks;
mod moods;
mod pace;
mod panels;
mod progress;
mod source;
mod text;
mod whole;
pub(super) use aloud::{chapter as read_along_chapter, recordings as read_along};
pub(super) use art::illustrations;
use cache::Tally;
pub(super) use finished::mark as mark_read;
pub(super) use listen::{audio, play, stream};
#[cfg(test)]
pub(super) use marks::{KEPT_DELETED_MS, MOST_DELETED, MOST_IN_EDITION, MOST_MARKS};
pub(super) use marks::{MOST_BYTES as MOST_MARK_BYTES, changes as marks, send as send_marks};
pub(super) use moods::one as moods;
pub(in crate::api) use moods::put as put_moods;
pub(super) use pace::pace;
pub(super) use panels::panels;
pub(super) use progress::{list as progress_list, one as progress, put as put_progress};
pub(super) use text::{chapter, image};
#[cfg(test)]
pub(super) use whole::disposition;
pub(super) use whole::{cover, download, stream_page};

/// SQL: whether the edition `e`, in the library `l`, is of a kind the apps are served: a
/// book's EPUB or PDF, a comic's archive, folder or PDF, an audiobook.
pub(super) const SERVED: &str = "((l.kind = 'books' AND e.format IN ('epub', 'pdf'))
    OR (l.kind = 'comics' AND e.format IN ('cbz', 'cbr', 'cb7', 'images', 'pdf'))
    OR (l.kind = 'audiobooks'
        AND e.format IN ('m4b', 'm4a', 'mp3', 'ogg', 'opus', 'flac', 'audio')))";

/// The tallest a page is served by default: a large phone's or a tablet's screen.
const PAGE_HEIGHT: u32 = 1800;
/// The widest a strip (a page at least [`STRIP`] times taller than wide) is served by default.
const STRIP_WIDTH: u32 = 1200;
const STRIP: u32 = 3;
/// The cover's width, and the large cover's.
const COVER_WIDTH: u32 = 600;
const COVER_LARGE_WIDTH: u32 = 1400;
/// The sizes a device may ask for, in pixels: rounded up to a multiple of [`STEP`], so the cache
/// holds a few sizes, not one per pixel.
const FEWEST: u32 = 200;
const MOST: u32 = 4000;
const STEP: u32 = 100;
/// Pages drawn at once: ffmpeg takes a core each.
pub(super) const DRAWING: usize = 2;

/// What serving pages needs: the database, where pages are cached, ffmpeg, and a limit on how
/// many are drawn at once.
#[derive(Clone)]
pub struct Pages {
    pub pool: SqlitePool,
    pub cache: PathBuf,
    pub ffmpeg: PathBuf,
    /// What draws a PDF's pages: Melete itself; none draws none.
    pub renderer: Option<PathBuf>,
    pub drawing: Arc<Semaphore>,
    pub tally: Arc<Mutex<Tally>>,
}

/// An edition the person may read, with what serving it needs.
#[derive(sqlx::FromRow)]
struct Edition {
    id: i64,
    root: String,
    rel_path: String,
    format: String,
    size: i64,
    modified_at: i64,
    title: String,
    series: Option<String>,
    series_number: Option<String>,
    series_order: Option<f64>,
    published: Option<String>,
    language: Option<String>,
    reading_direction: Option<String>,
    category: Option<String>,
    /// What it's about, as its file says: a JSON array.
    subjects: String,
    cover: Option<String>,
}

impl Edition {
    /// Which way its pages read: as its file says, else right to left in a manga library.
    fn direction(&self) -> &'static str {
        match (self.reading_direction.as_deref(), self.category.as_deref()) {
            (Some("rtl"), _) | (None, Some("manga")) => "rtl",
            _ => "ltr",
        }
    }

    /// Whether it's a webtoon, read by scrolling down it: its file says so, or its pages are
    /// strips, most of them at least twice as tall as wide.
    fn scrolled(&self, pages: &[PageLink]) -> bool {
        let subjects: Vec<String> = serde_json::from_str(&self.subjects).unwrap_or_default();
        let says = subjects.iter().any(|subject| {
            let plain: String = subject.chars().filter(|c| c.is_alphanumeric()).collect();
            let plain = plain.to_lowercase();
            ["webtoon", "webtoons", "longstrip"].contains(&plain.as_str())
        });
        let strips = pages
            .iter()
            .filter(|page| page.height >= page.width.saturating_mul(2))
            .count();
        says || strips * 2 > pages.len()
    }
}

/// The edition `id` when it's a readable comic or book the person may see.
async fn edition(
    pool: &SqlitePool,
    current: &CurrentUser,
    id: i64,
) -> Result<Option<Edition>, ApiError> {
    edition_seen_with(pool, &current.access, id).await
}

/// The edition `id` when it's a readable comic, book or audiobook someone with `access` may see.
async fn edition_seen_with(
    pool: &SqlitePool,
    access: &crate::access::Access,
    id: i64,
) -> Result<Option<Edition>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, l.path AS root, e.rel_path, e.format, e.size, e.modified_at, e.title,
             s.name AS series, w.series_number,
             iif(w.chapter, NULL, w.series_order) AS series_order, e.published, e.language,
             e.reading_direction, l.category, e.subjects, e.cover
         FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE e.id = ? AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND {SERVED} AND {}",
        access.edition_sql("e")
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such book or page")
}

/// A Divina manifest, in the shape the reader app decodes.
#[derive(Debug, Serialize)]
pub(super) struct Manifest {
    #[serde(rename = "@context")]
    context: &'static str,
    metadata: Metadata,
    links: Vec<Link>,
    #[serde(rename = "readingOrder")]
    reading_order: Vec<PageLink>,
    toc: Vec<Chapter>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    #[serde(rename = "@type")]
    kind: &'static str,
    conforms_to: &'static str,
    title: String,
    series: Option<String>,
    /// Its number in its series, when whole.
    position: Option<i64>,
    /// Its number as written ("10.5").
    number: Option<String>,
    published: Option<i64>,
    language: Option<String>,
    /// `rtl` or `ltr`: the file's own, else `rtl` in a manga library, else `ltr`.
    reading_progression: &'static str,
    /// `scrolled` for a webtoon; not there for a comic read a page at a time.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<&'static str>,
    number_of_pages: usize,
    /// Whether its pages can be fetched: always, once listed.
    prepared: bool,
}

#[derive(Debug, Serialize)]
struct Link {
    rel: &'static str,
    href: std::borrow::Cow<'static, str>,
    #[serde(rename = "type")]
    media_type: &'static str,
}

#[derive(Debug, Serialize)]
struct PageLink {
    href: String,
    #[serde(rename = "type")]
    media_type: &'static str,
    width: u32,
    height: u32,
    properties: PageProperties,
}

#[derive(Debug, Serialize)]
struct PageProperties {
    /// `center` for a spread, which takes the whole screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<&'static str>,
    double: bool,
}

#[derive(Debug, Serialize)]
struct Chapter {
    /// Its number, when its name has one.
    number: Option<String>,
    title: String,
    /// The index of its first page.
    start: usize,
    href: String,
}

/// A page as stored: width, height, whether it's a spread, its chapter.
type PageRow = (Option<i64>, Option<i64>, bool, Option<String>);

/// The chapter named `name` (a folder's name, or the number a page's name gave), starting at
/// page `start`.
fn chapter_at(name: &str, start: usize) -> Chapter {
    let bare = crate::books::naming::Number::parse(name);
    let number = bare
        .clone()
        .or_else(|| crate::books::naming::comic(name, true).number)
        .map(|n| n.text);
    Chapter {
        title: match bare {
            Some(n) => format!("Chapter {}", n.text),
            None => name.to_owned(),
        },
        number,
        start,
        href: page_file(start),
    }
}

/// A page's file name: `p000.jpg` for the first.
fn page_file(number: usize) -> String {
    format!("p{number:03}.jpg")
}

/// The page number `file` gives, when it's exactly as [`page_file`] writes it: `p001.jpg`, not
/// `p0001.jpg`, so each page is cached once.
fn page_number(file: &str) -> Option<usize> {
    let digits = file.strip_prefix('p')?.strip_suffix(".jpg")?;
    let number = digits.parse().ok()?;
    (file == page_file(number)).then_some(number)
}

/// `GET /api/v1/books/editions/{id}/manifest.json`: a comic's Divina manifest, or a book's
/// (see [`text::manifest`]).
pub(super) async fn manifest(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Response, ApiError> {
    let Some(edition) = edition(&state.pool, &current, id).await? else {
        return Err(not_found());
    };
    let alternates = listen::alternates(&state.pool, &current, id).await?;
    if edition.format == "epub" {
        return text::manifest(&state, edition, alternates).await;
    }
    if listen::is_audio(&edition.format) {
        return listen::manifest(&state, edition, alternates).await;
    }
    let pages: Vec<PageRow> = sqlx::query_as(
        "SELECT width, height, double, chapter FROM book_pages WHERE edition_id = ?
         ORDER BY number",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut reading_order = Vec::with_capacity(pages.len());
    let mut toc: Vec<Chapter> = Vec::new();
    let mut last: Option<String> = None;
    for (index, (width, height, double, chapter)) in pages.into_iter().enumerate() {
        let size = width
            .zip(height)
            .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)));
        // Read before pages had sizes: not served until it's read again.
        let Some((width, height)) = size else {
            return Err(not_found());
        };
        if let Some(name) = chapter
            && last.as_ref() != Some(&name)
        {
            toc.push(chapter_at(&name, index));
            last = Some(name);
        }
        reading_order.push(PageLink {
            href: page_file(index),
            media_type: "image/jpeg",
            width,
            height,
            properties: PageProperties {
                page: double.then_some("center"),
                double,
            },
        });
    }
    if reading_order.is_empty() {
        return Err(not_found());
    }
    let direction = edition.direction();
    let layout = edition.scrolled(&reading_order).then_some("scrolled");
    let position = edition
        .series_order
        .filter(|n| n.fract() == 0.0 && n.abs() < 1e12)
        .map(|n| n as i64);
    Ok(Json(Manifest {
        context: "https://readium.org/webpub-manifest/context.jsonld",
        metadata: Metadata {
            kind: "http://schema.org/ComicIssue",
            conforms_to: "https://readium.org/webpub-manifest/profiles/divina",
            title: edition.title,
            series: edition.series,
            position,
            number: edition.series_number,
            published: edition
                .published
                .as_deref()
                .and_then(|p| p.get(..4))
                .and_then(|y| y.parse().ok()),
            language: edition.language,
            reading_progression: direction,
            layout,
            number_of_pages: reading_order.len(),
            prepared: true,
        },
        links: [
            Link {
                rel: "self",
                href: "manifest.json".into(),
                media_type: "application/divina+json",
            },
            Link {
                rel: "cover",
                href: "cover.jpg".into(),
                media_type: "image/jpeg",
            },
        ]
        .into_iter()
        .chain(alternates)
        .collect(),
        reading_order,
        toc,
    })
    .into_response())
}

/// The size a device asks for: at most this tall or this wide, in pixels.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Asked {
    height: Option<u32>,
    width: Option<u32>,
}

/// `GET /api/v1/books/editions/{id}/{file}`: a comic's page (`p000.jpg`…) or an edition's
/// cover (`cover.jpg`, `cover-large.jpg`), as a JPEG no larger than asked, or than the default.
pub(super) async fn file(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
    Query(asked): Query<Asked>,
) -> Result<Response, ApiError> {
    let Some(edition) = edition(&state.pool, &current, id).await? else {
        return Err(not_found());
    };
    // The cache's names come from the edition and the stored page, never from the request.
    let (file, name, (most_width, most_height)) = match file.as_str() {
        "cover.jpg" => (
            "cover.jpg".to_owned(),
            edition.cover.clone(),
            (COVER_WIDTH, u32::MAX),
        ),
        "cover-large.jpg" => (
            "cover-large.jpg".to_owned(),
            edition.cover.clone(),
            (COVER_LARGE_WIDTH, u32::MAX),
        ),
        _ => match page(&state.pool, &edition, &file).await? {
            Some((file, name, width, height)) => (file, Some(name), bounds(&asked, width, height)),
            None => (String::new(), None, (0, 0)),
        },
    };
    let Some(name) = name else {
        return Err(not_found());
    };
    draw::drawn(&state, &edition, &file, (most_width, most_height), async {
        Ok(Some(name))
    })
    .await
}

/// The comic page `file` names (`p000.jpg`): that name as stored, its name in the archive or
/// folder, and its size.
async fn page(
    pool: &SqlitePool,
    edition: &Edition,
    file: &str,
) -> Result<Option<(String, String, u32, u32)>, ApiError> {
    if edition.format == "epub" {
        return Ok(None);
    }
    let Some(number) = page_number(file).and_then(|n| i64::try_from(n).ok()) else {
        return Ok(None);
    };
    let row: Option<(i64, String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT number, name, width, height FROM book_pages WHERE edition_id = ? AND number = ?",
    )
    .bind(edition.id)
    .bind(number)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(number, name, width, height)| {
        Some((
            page_file(usize::try_from(number).ok()?),
            name,
            u32::try_from(width?).ok()?,
            u32::try_from(height?).ok()?,
        ))
    }))
}

/// The box a page is drawn into: what was asked, rounded up to a step and kept within bounds,
/// else the default (a screen's height, or for a strip a screen's width).
fn bounds(asked: &Asked, width: u32, height: u32) -> (u32, u32) {
    // One of the fixed sizes, the first at least what was asked: the cache's folder for the
    // size is named from that list, never from the request.
    let step = |n: Option<u32>| match n {
        None => u32::MAX,
        Some(n) => {
            let asked = n.clamp(FEWEST, MOST);
            (FEWEST..=MOST.div_ceil(STEP) * STEP)
                .step_by(STEP as usize)
                .find(|&size| size >= asked)
                .unwrap_or(MOST)
        }
    };
    match (asked.width, asked.height) {
        (None, None) if height >= width.saturating_mul(STRIP) => (STRIP_WIDTH, u32::MAX),
        (None, None) => (u32::MAX, PAGE_HEIGHT),
        (w, h) => (step(w), step(h)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_sizes_are_rounded_and_bounded() {
        let asked = |width, height| Asked { width, height };
        assert_eq!(bounds(&asked(None, None), 1000, 1500), (u32::MAX, 1800));
        assert_eq!(bounds(&asked(None, None), 800, 2400), (1200, u32::MAX));
        assert_eq!(bounds(&asked(None, Some(1234)), 1, 1), (u32::MAX, 1300));
        assert_eq!(bounds(&asked(Some(1), None), 1, 1), (200, u32::MAX));
        assert_eq!(bounds(&asked(Some(99_999), Some(5)), 1, 1), (4000, 200));
    }

    #[test]
    fn chapters_are_named_by_number_or_folder() {
        let c = chapter_at("12.5", 3);
        assert_eq!(
            (c.number.as_deref(), c.title.as_str(), c.href.as_str()),
            (Some("12.5"), "Chapter 12.5", "p003.jpg")
        );
        let c = chapter_at("Chapter 2 - The Sea", 0);
        assert_eq!(c.title, "Chapter 2 - The Sea");
        assert_eq!(c.number.as_deref(), Some("2"));
    }
}
