//! Reading progress: each person's place in each book or comic, as a Readium Locator in the flat
//! shape the reader app keeps (the resource, the progression through it and through the whole
//! publication, its title and a few words of text), with the device that wrote it and when.
//! The newest place wins: a device writing an older one than is kept is answered with the
//! kept one, so a reader is told when another device has gone further. Only for editions the
//! person may see, and only places in them: a chapter the book has, or a page the comic has.

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::text::chapter_number;
use super::{Edition, Pages, SERVED, edition, listen, not_found, page};

/// Longest a chapter's title may be, a locator's text, and a device's name, in characters.
const LONGEST_TITLE: usize = 500;
const LONGEST_TEXT: usize = 1_000;
const LONGEST_DEVICE: usize = 100;
/// How far ahead of the server's clock a device's time may be: a later one is taken as now, so
/// a clock set wrong can't keep its place winning for ever.
pub(super) const AHEAD_MS: i64 = 60_000;

/// A place in an edition, as written and as kept.
#[derive(Debug, Deserialize, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::books) struct Locator {
    /// The resource, as the manifest names it: `chapters/c003.json` or `p012.jpg`.
    href: String,
    /// Through the resource, 0 to 1.
    progression: f64,
    /// Through the whole publication, 0 to 1.
    total_progression: f64,
    title: Option<String>,
    /// A few words before the place, for "where you left off".
    text: Option<String>,
    /// When it was read there, in Unix milliseconds; now when not given.
    #[serde(default)]
    updated: Option<i64>,
    /// The device that read there, as it names itself.
    #[serde(default)]
    device: Option<String>,
}

/// What a write answers: the place kept, and whether it's the one written.
#[derive(Debug, Serialize)]
pub(in crate::api::books) struct Written {
    locator: Locator,
    saved: bool,
}

/// One place in the list of a person's places.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub(in crate::api::books) struct Place {
    /// The edition's id, as text, as the library lists it.
    #[sqlx(skip)]
    edition: String,
    #[serde(skip)]
    edition_id: i64,
    #[serde(flatten)]
    #[sqlx(flatten)]
    locator: Locator,
}

pub(super) fn bad(message: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}

/// The place kept for the person in edition `id`.
async fn kept(pool: &SqlitePool, user: i64, id: i64) -> Result<Option<Locator>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT href, progression, total_progression, title, text, updated_at AS updated, device
         FROM book_progress WHERE user_id = ? AND edition_id = ?",
    )
    .bind(user)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// `GET /api/v1/books/editions/{id}/progress`: the person's place in it; a 404 when they
/// haven't one, or may not see the edition.
pub(in crate::api::books) async fn one(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<Locator>, ApiError> {
    edition(&state.pool, &current, id)
        .await?
        .ok_or_else(not_found)?;
    kept(&state.pool, current.user.id, id)
        .await?
        .map(Json)
        .ok_or_else(not_found)
}

/// Whether `href` names a resource of `edition`: a chapter of a book, a page of a comic, a
/// part of an audiobook.
pub(super) async fn names_a_resource(
    pool: &SqlitePool,
    edition: &Edition,
    href: &str,
) -> Result<bool, ApiError> {
    if listen::is_audio(&edition.format) {
        return Ok(listen::part(pool, edition, href).await?.is_some());
    }
    if edition.format != "epub" {
        return Ok(page(pool, edition, href).await?.is_some());
    }
    let Some(number) = chapter_number(href).and_then(|n| i64::try_from(n).ok()) else {
        return Ok(false);
    };
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM book_chapters WHERE edition_id = ? AND number = ?")
            .bind(edition.id)
            .bind(number)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// `PUT /api/v1/books/editions/{id}/progress`: keeps the person's place, unless the one kept
/// is newer; answers with the place kept.
pub(in crate::api::books) async fn put(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
    Json(mut locator): Json<Locator>,
) -> Result<Json<Written>, ApiError> {
    let fraction = |n: f64| n.is_finite() && (0.0..=1.0).contains(&n);
    if !fraction(locator.progression) || !fraction(locator.total_progression) {
        return Err(bad("progressions are 0 to 1"));
    }
    let long = |text: &Option<String>, most: usize| {
        text.as_ref().is_some_and(|t| t.chars().count() > most)
    };
    if long(&locator.title, LONGEST_TITLE)
        || long(&locator.text, LONGEST_TEXT)
        || long(&locator.device, LONGEST_DEVICE)
    {
        return Err(bad(
            "a title is at most 500 characters, text 1,000 and a device's name 100",
        ));
    }
    if locator.updated.is_some_and(|u| u < 0) {
        return Err(bad("updated is a time in Unix milliseconds"));
    }
    let edition = edition(&state.pool, &current, id)
        .await?
        .ok_or_else(not_found)?;
    if !names_a_resource(&state.pool, &edition, &locator.href).await? {
        return Err(bad("href isn't a chapter or page of this edition"));
    }
    let now = crate::db::unix_now() * 1000;
    let updated = locator
        .updated
        .map_or(now, |u| if u > now + AHEAD_MS { now } else { u });
    locator.updated = Some(updated);
    // The place kept, sent again: it was in the history once, and may have been deleted since.
    let again: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM book_progress WHERE user_id = ? AND edition_id = ?
             AND updated_at = ? AND device IS ?)",
    )
    .bind(current.user.id)
    .bind(id)
    .bind(updated)
    .bind(&locator.device)
    .fetch_one(&state.pool)
    .await?;
    let saved = sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             title, text, device, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, edition_id) DO UPDATE SET
             href = excluded.href, progression = excluded.progression,
             total_progression = excluded.total_progression, title = excluded.title,
             text = excluded.text, device = excluded.device, updated_at = excluded.updated_at
         WHERE excluded.updated_at >= book_progress.updated_at",
    )
    .bind(current.user.id)
    .bind(id)
    .bind(&locator.href)
    .bind(locator.progression)
    .bind(locator.total_progression)
    .bind(&locator.title)
    .bind(&locator.text)
    .bind(&locator.device)
    .bind(updated)
    .execute(&state.pool)
    .await?
    .rows_affected()
        == 1;
    let place = crate::reading_history::Place {
        user_id: current.user.id,
        edition_id: id,
        device: locator.device.as_deref().unwrap_or_default(),
        at_ms: updated,
        progression: locator.total_progression,
    };
    if !again {
        crate::reading_history::kept(&state.pool, &place).await?;
    }
    let locator = kept(&state.pool, current.user.id, id)
        .await?
        .ok_or_else(not_found)?;
    Ok(Json(Written { locator, saved }))
}

/// `GET /api/v1/books/progress`: the person's places in every edition they may still see,
/// newest first.
pub(in crate::api::books) async fn list(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Vec<Place>>, ApiError> {
    Ok(Json(places(&state.pool, &current, None).await?))
}

/// The person's places in every edition they may still see, or in those of the JSON list `of`,
/// newest first.
pub(super) async fn places(
    pool: &SqlitePool,
    current: &CurrentUser,
    of: Option<&str>,
) -> Result<Vec<Place>, ApiError> {
    let mut places: Vec<Place> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.edition_id, p.href, p.progression, p.total_progression, p.title, p.text,
             p.updated_at AS updated, p.device
         FROM book_progress p
         JOIN book_editions e ON e.id = p.edition_id
         JOIN libraries l ON l.id = e.library_id
         WHERE p.user_id = ?1 AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND (?2 IS NULL OR e.id IN (SELECT value FROM json_each(?2)))
           AND {SERVED} AND {}
         ORDER BY p.updated_at DESC, p.edition_id",
        current.access.edition_sql("e")
    )))
    .bind(current.user.id)
    .bind(of)
    .fetch_all(pool)
    .await?;
    for place in &mut places {
        place.edition = place.edition_id.to_string();
    }
    Ok(places)
}
