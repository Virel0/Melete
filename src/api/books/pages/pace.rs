//! How fast a person reads and how long a book or comic has left for them, from their own
//! sittings (`crate::reading_history`): words a minute for a book, pages a minute for a comic
//! or a PDF. Learned from this edition once they've read it for a while, else from others of its
//! kind; until there's enough to go by, no time is given rather than a guess. Theirs alone, and
//! nothing new is kept.

use axum::extract::{Path as UrlPath, State};
use axum::{Extension, Json};
use serde::Serialize;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::{Edition, Pages, edition, listen, not_found};

/// Reading it takes to learn a speed from.
const ENOUGH_MS: i64 = 10 * 60 * 1000;
/// The sittings a speed is learned from: the latest ones.
const SITTINGS: i64 = 20;
/// A sitting shorter than this is looking something up.
const SHORTEST_MS: i64 = 60 * 1000;
/// Slower or faster than anyone reads: a book left open, or leafed through. Words and pages a
/// minute.
const WORDS: (f64, f64) = (40.0, 1000.0);
const PAGES: (f64, f64) = (0.2, 40.0);

/// Reading speed, and what's left.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::books) struct Pace {
    /// What it's counted in: `words` or `pages`.
    unit: &'static str,
    /// The edition's own, all of it.
    total: i64,
    /// Read so far, by the place kept.
    read: i64,
    /// Words or pages a minute; none until enough has been read.
    per_minute: Option<f64>,
    /// What it was learned from: `this` edition or `others` of its kind.
    learned_from: Option<&'static str>,
    /// Minutes left to the end, at that speed.
    minutes_left: Option<i64>,
}

/// `GET /api/v1/books/editions/{id}/pace`: how fast the person reads the edition, and how long
/// it has left. A 404 for an audiobook, whose length is known, and for a book read by the scan
/// before its words were counted.
pub(in crate::api::books) async fn pace(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<Pace>, ApiError> {
    let edition = edition(&state.pool, &current, id)
        .await?
        .filter(|e| !listen::is_audio(&e.format))
        .ok_or_else(not_found)?;
    let me = current.user.id;
    let (unit, within) = if edition.format == "epub" {
        ("words", WORDS)
    } else {
        ("pages", PAGES)
    };
    let (total, through): (i64, f64) = sqlx::query_as(
        "SELECT CASE e.format WHEN 'epub'
                 THEN (SELECT coalesce(sum(words), 0) FROM book_chapters WHERE edition_id = e.id)
                 ELSE (SELECT count(*) FROM book_pages WHERE edition_id = e.id) END,
             coalesce((SELECT total_progression FROM book_progress
                 WHERE edition_id = e.id AND user_id = ?), 0.0)
         FROM book_editions e WHERE e.id = ?",
    )
    .bind(me)
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    if total == 0 {
        return Err(not_found());
    }
    let mut speed = None;
    for (of, only) in [("this", true), ("others", false)] {
        if let Some(per_minute) = learned(&state, me, &edition, only, within).await? {
            speed = Some((per_minute, of));
            break;
        }
    }
    let left = total as f64 * (1.0 - through);
    Ok(Json(Pace {
        unit,
        total,
        read: (total as f64 * through).round() as i64,
        per_minute: speed.map(|(s, _)| (s * 10.0).round() / 10.0),
        learned_from: speed.map(|(_, of)| of),
        minutes_left: speed.map(|(s, _)| (left / s).ceil() as i64),
    }))
}

/// Words or pages a minute over the person's latest sittings: with the edition alone (`only`),
/// or with everything of its kind (books in words, books in pages, manga, comics). None until
/// there's [`ENOUGH_MS`] of them.
async fn learned(
    state: &Pages,
    me: i64,
    edition: &Edition,
    only: bool,
    (slowest, fastest): (f64, f64),
) -> Result<Option<f64>, ApiError> {
    let (ms, units): (i64, f64) = sqlx::query_as(
        "WITH mine AS (
             SELECT h.id, h.read_ms, h.edition_id, (h.furthest - h.from_progression)
                 * CASE e.format WHEN 'epub'
                     THEN (SELECT coalesce(sum(words), 0) FROM book_chapters
                           WHERE edition_id = e.id)
                     ELSE coalesce(e.pages, 0) END AS units
             FROM reading_history h
             JOIN book_editions e ON e.id = h.edition_id
             JOIN libraries l ON l.id = e.library_id
             JOIN book_editions this ON this.id = ?2
             JOIN libraries here ON here.id = this.library_id
             WHERE h.user_id = ?1 AND h.read_ms >= ?4
                 AND CASE WHEN ?3 THEN h.edition_id = ?2
                     ELSE l.kind = here.kind AND l.category IS here.category
                         AND (e.format = 'epub') = (this.format = 'epub') END)
         SELECT coalesce(sum(read_ms), 0), coalesce(sum(units), 0.0) FROM (
             SELECT read_ms, units FROM mine
             WHERE units * 60000.0 / read_ms BETWEEN ?5 AND ?6
             ORDER BY id DESC LIMIT ?7)",
    )
    .bind(me)
    .bind(edition.id)
    .bind(only)
    .bind(SHORTEST_MS)
    .bind(slowest)
    .bind(fastest)
    .bind(SITTINGS)
    .fetch_one(&state.pool)
    .await?;
    Ok((ms >= ENOUGH_MS).then(|| units * 60_000.0 / ms as f64))
}
