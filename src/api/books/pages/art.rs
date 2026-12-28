//! A book's own pictures and where each one falls, so a reader app can show one across the whole
//! screen between two chapters. Found by rule from the chapters' blocks, read from the EPUB on
//! each request as a chapter is; a small, thin or often repeated picture is an ornament of the
//! page, not an illustration, and is left out.

use std::collections::HashMap;
use std::path::Path;

use axum::extract::{Path as UrlPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::Pages;
use super::text::{READING, Served, book, chapter_file, read_blocks, reading};
use crate::books::contents;

/// Shorter than this on its short side, in pixels, a picture is an ornament.
const SMALLEST: u32 = 300;
/// This many times longer than wide, or wider than tall, it's a rule or a border.
const THINNEST: u32 = 3;
/// Used more often than this, it's part of the book's design.
const MOST_USES: usize = 2;
/// Most illustrations answered.
const MOST: usize = 2_000;

/// A book's illustrations, in reading order.
#[derive(Debug, Serialize)]
struct Illustrations {
    illustrations: Vec<Illustration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Illustration {
    /// Its chapter, as the manifest names it.
    href: String,
    /// Its place among the chapter's blocks.
    block: usize,
    /// Where it falls: `opening` before the chapter's first paragraph, `closing` after its
    /// last, else `within`.
    place: &'static str,
    src: String,
    w: u32,
    h: u32,
}

/// `GET /api/v1/books/editions/{id}/illustrations`: the book's own pictures by where they fall.
pub(in crate::api::books) async fn illustrations(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Response, ApiError> {
    let edition = book(&state, &current, id).await?;
    // A chapter the scan found no image in isn't read.
    let chapters: Vec<(i64, String)> = sqlx::query_as(
        "SELECT number, parts FROM book_chapters WHERE edition_id = ? AND images > 0
         ORDER BY number",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut parts: Vec<(usize, Vec<String>)> = Vec::with_capacity(chapters.len());
    for (number, list) in chapters {
        parts.push((usize::try_from(number)?, serde_json::from_str(&list)?));
    }
    let illustrations = if parts.is_empty() {
        Vec::new()
    } else {
        let _turn = READING
            .acquire()
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "shutting down"))?;
        reading(&edition, move |path| read(&path, &parts)).await?
    };
    Ok((
        [(header::CACHE_CONTROL, "private, max-age=3600")],
        Json(Illustrations { illustrations }),
    )
        .into_response())
}

/// The illustrations in the chapters `chapters` (each its number and documents) of the book at
/// `path`.
fn read(path: &Path, chapters: &[(usize, Vec<String>)]) -> anyhow::Result<Vec<Illustration>> {
    let (mut archive, layout) = contents::open(path)?;
    let mut found = Vec::new();
    for (number, parts) in chapters {
        let (blocks, _) = read_blocks(&mut archive, &layout, parts)?;
        found.extend(pictures(&chapter_file(*number), &blocks));
    }
    Ok(kept(found))
}

/// The pictures among a chapter's `blocks`, the chapter named `href`.
fn pictures(href: &str, blocks: &[Served]) -> Vec<Illustration> {
    let first = blocks.iter().position(|b| b.t == "p");
    let last = blocks.iter().rposition(|b| b.t == "p");
    blocks
        .iter()
        .enumerate()
        .filter_map(|(block, b)| {
            Some(Illustration {
                href: href.to_owned(),
                block,
                place: match (first, last) {
                    (Some(first), _) if block > first => {
                        if last.is_some_and(|last| block > last) {
                            "closing"
                        } else {
                            "within"
                        }
                    }
                    _ => "opening",
                },
                src: b.src.clone()?,
                w: b.w?,
                h: b.h?,
            })
        })
        .collect()
}

/// `found` without the ornaments.
fn kept(found: Vec<Illustration>) -> Vec<Illustration> {
    let mut uses: HashMap<String, usize> = HashMap::new();
    for picture in &found {
        *uses.entry(picture.src.clone()).or_default() += 1;
    }
    found
        .into_iter()
        .filter(|p| {
            let (short, long) = (p.w.min(p.h), p.w.max(p.h));
            short >= SMALLEST && long < short.saturating_mul(THINNEST) && uses[&p.src] <= MOST_USES
        })
        .take(MOST)
        .collect()
}
