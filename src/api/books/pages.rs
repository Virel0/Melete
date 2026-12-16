//! A comic's pages for the reader apps: its manifest in the Readium Divina shape (each page's
//! size, which way it reads, its chapters) and its pages and cover as JPEGs sized for the
//! device, made once by ffmpeg and cached in Melete's own data. Pages are read from the archive
//! or folder in the library, never unpacked to disk there, and only for editions the person may
//! see. The cache is kept small (see [`cache`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use super::super::ApiError;
use super::super::auth::CurrentUser;

mod cache;
mod source;
use cache::{Tally, forget_older, note_cached};
use source::{drawable, read_source};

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
/// The longest side a JPEG can have (65,535, less a margin ffmpeg's encoder wants).
const JPEG_MOST_SIDE: u32 = 65_500;

/// What serving pages needs: the database, where pages are cached, ffmpeg, and a limit on how
/// many are drawn at once.
#[derive(Clone)]
pub struct Pages {
    pub pool: SqlitePool,
    pub cache: PathBuf,
    pub ffmpeg: PathBuf,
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
    cover: Option<String>,
}

/// The edition `id` when it's a readable comic or book the person may see.
async fn edition(
    pool: &SqlitePool,
    current: &CurrentUser,
    id: i64,
) -> Result<Option<Edition>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, l.path AS root, e.rel_path, e.format, e.size, e.modified_at, e.title,
             s.name AS series, w.series_number, w.series_order, e.published, e.language,
             e.reading_direction, l.category, e.cover
         FROM book_editions e
         JOIN libraries l ON l.id = e.library_id
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE e.id = ? AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND ((l.kind = 'books' AND e.format = 'epub')
                OR (l.kind = 'comics' AND e.format IN ('cbz', 'images')))
           AND {}",
        current.access.edition_sql("e")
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
    number_of_pages: usize,
    /// Whether its pages can be fetched: always, once listed.
    prepared: bool,
}

#[derive(Debug, Serialize)]
struct Link {
    rel: &'static str,
    href: &'static str,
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

/// `GET /api/v1/books/editions/{id}/manifest.json`: a comic's Divina manifest.
pub(super) async fn manifest(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<Manifest>, ApiError> {
    let Some(edition) = edition(&state.pool, &current, id).await? else {
        return Err(not_found());
    };
    if edition.format == "epub" {
        return Err(not_found());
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
    let direction = match (
        edition.reading_direction.as_deref(),
        edition.category.as_deref(),
    ) {
        (Some("rtl"), _) | (None, Some("manga")) => "rtl",
        _ => "ltr",
    };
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
            number_of_pages: reading_order.len(),
            prepared: true,
        },
        links: vec![
            Link {
                rel: "self",
                href: "manifest.json",
                media_type: "application/divina+json",
            },
            Link {
                rel: "cover",
                href: "cover.jpg",
                media_type: "image/jpeg",
            },
        ],
        reading_order,
        toc,
    }))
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
    let id = edition.id;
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
    let stamp = format!("{}-{}", edition.size, edition.modified_at);
    let side = |n: u32| {
        if n == u32::MAX {
            "any".to_owned()
        } else {
            n.to_string()
        }
    };
    let stamped = state.cache.join(id.to_string()).join(&stamp);
    let cached = stamped
        .join(format!("{}x{}", side(most_width), side(most_height)))
        .join(&file);
    // Noted when the image can't be drawn at all, so it isn't read again for every request.
    let broken = stamped.join(format!("{file}.broken"));
    let jpeg = match tokio::fs::read(&cached).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if tokio::fs::try_exists(&broken).await.unwrap_or(false) {
                return Err(not_found());
            }
            // One at a time per core given to drawing: each holds its page in memory.
            let _drawing = state.drawing.acquire().await?;
            let source = read_source(&edition, name).await?;
            let Some((width, height)) = drawable(&source) else {
                forget_older(&state.cache.join(id.to_string()), &stamp).await;
                if let Err(err) = super::super::media::save_atomically(&broken, b"").await {
                    tracing::warn!(error = format!("{err:#}"), "could not note a broken page");
                }
                return Err(not_found());
            };
            let (to_width, to_height) = fit(width, height, most_width, most_height);
            let filter = format!("scale={to_width}:{to_height}:flags=lanczos");
            let jpeg =
                match super::super::local_artwork::to_jpeg(&state.ffmpeg, &source, &filter).await {
                    Ok(jpeg) => jpeg,
                    Err(err) => {
                        tracing::warn!(error = format!("{err:#}"), "could not draw a comic page");
                        return Err(not_found());
                    }
                };
            forget_older(&state.cache.join(id.to_string()), &stamp).await;
            if let Err(err) = super::super::media::save_atomically(&cached, &jpeg).await {
                tracing::warn!(error = format!("{err:#}"), "could not cache a comic page");
            }
            note_cached(&state, jpeg.len() as u64);
            jpeg
        }
        Err(err) => return Err(err.into()),
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        jpeg,
    )
        .into_response())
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
    // Only the page's own name: `p001.jpg`, not `p0001.jpg`, so each page is cached once.
    let Some(number) = file
        .strip_prefix('p')
        .and_then(|f| f.strip_suffix(".jpg"))
        .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&n| file == page_file(n))
    else {
        return Ok(None);
    };
    let Ok(number) = i64::try_from(number) else {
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

/// The size an image of `width` by `height` is drawn at to fit within `most_width` by
/// `most_height`: never larger than it is nor than a JPEG can be, its shape kept, both sides
/// even (as JPEG's chroma wants).
fn fit(width: u32, height: u32, most_width: u32, most_height: u32) -> (u32, u32) {
    let scale = 1f64
        .min(f64::from(most_width.min(JPEG_MOST_SIDE)) / f64::from(width))
        .min(f64::from(most_height.min(JPEG_MOST_SIDE)) / f64::from(height));
    let even = |n: f64| ((n.round() as u32) / 2 * 2).max(2);
    (
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_the_box_without_growing() {
        assert_eq!(fit(1000, 1500, u32::MAX, 1800), (1000, 1500));
        assert_eq!(fit(2000, 3000, u32::MAX, 1800), (1200, 1800));
        assert_eq!(fit(801, 1201, u32::MAX, 600), (400, 600));
        assert_eq!(fit(800, 24_000, 1200, u32::MAX), (800, 24_000));
        assert_eq!(fit(1600, 24_000, 1200, u32::MAX), (1200, 18_000));
        // Never longer than a JPEG can be, its shape kept.
        assert_eq!(fit(1000, 80_000, 1200, u32::MAX), (818, 65_500));
        assert_eq!(fit(80_000, 1000, u32::MAX, 1800), (65_500, 818));
        assert_eq!(fit(100, 1_000_000, u32::MAX, u32::MAX), (6, 65_500));
    }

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
