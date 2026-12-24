//! KOReader's progress sync, under `/api/v1/koreader` (KOReader's "custom sync server" is set
//! to that address): `GET /users/auth` to check the user name and key, `PUT /syncs/progress`
//! to keep a document's place, and `GET /syncs/progress/{document}` to read it back. A reader
//! signs in with a reading key ([`super::auth::require_reader`]); KOReader's own sign-up isn't
//! offered, as keys are made on the person's account page.
//!
//! KOReader's place is kept as it gives it, for its other devices. When the document is a
//! comic's CBZ or a PDF the person may see, its page also becomes their place in that edition
//! (the reader app's Locator), and a newer place written there is answered back as a page. A
//! place in an EPUB is KOReader's own position in the text, which has no Locator to match, so
//! it stays KOReader's alone.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, Reader, require_reader};
use super::{ApiError, bad_request};
use crate::koreader::{Naming, edition_named, is_document};

/// Longest a position and a device's name or id may be, in characters.
const LONGEST_PROGRESS: usize = 500;
const LONGEST_DEVICE: usize = 100;
/// The device a place written in the reader app is answered as.
const MELETE: &str = "Melete";

/// The routes, for a person's reading key or a token that reaches them.
pub fn routes(pool: SqlitePool, limiter: Arc<crate::auth::LoginLimiter>) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter,
    };
    Router::new()
        .route("/api/v1/koreader/users/auth", get(authorized))
        .route("/api/v1/koreader/syncs/progress", put(keep))
        .route("/api/v1/koreader/syncs/progress/{document}", get(read))
        .route_layer(middleware::from_fn_with_state(auth, require_reader))
        .layer(Extension(Naming::default()))
        .with_state(pool)
}

/// `GET /api/v1/koreader/users/auth`: the key is right (the layer checked it).
async fn authorized() -> Json<Value> {
    Json(json!({ "authorized": "OK" }))
}

/// A place as KOReader sends it.
#[derive(Deserialize)]
struct Place {
    document: String,
    progress: String,
    percentage: f64,
    device: String,
    device_id: String,
}

/// `PUT /api/v1/koreader/syncs/progress`: keeps the place; when it's a page of a CBZ or PDF the
/// person may see, that's their place there too.
async fn keep(
    State(pool): State<SqlitePool>,
    Extension(naming): Extension<Naming>,
    Extension(reader): Extension<Reader>,
    Json(place): Json<Place>,
) -> Result<Json<Value>, ApiError> {
    let long = |text: &str, most: usize| text.chars().count() > most;
    if !is_document(&place.document) {
        return Err(bad_request("document is KOReader's 32-digit hex name"));
    }
    if place.progress.is_empty() || long(&place.progress, LONGEST_PROGRESS) {
        return Err(bad_request("progress is 1 to 500 characters"));
    }
    if !(place.percentage.is_finite() && (0.0..=1.0).contains(&place.percentage)) {
        return Err(bad_request("percentage is 0 to 1"));
    }
    if long(&place.device, LONGEST_DEVICE) || long(&place.device_id, LONGEST_DEVICE) {
        return Err(bad_request(
            "a device's name and id are at most 100 characters",
        ));
    }
    let document = place.document.to_ascii_lowercase();
    let now = crate::db::unix_now();
    sqlx::query(
        "INSERT INTO koreader_progress (user_id, document, progress, percentage, device,
             device_id, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, document) DO UPDATE SET progress = excluded.progress,
             percentage = excluded.percentage, device = excluded.device,
             device_id = excluded.device_id, updated_at = excluded.updated_at",
    )
    .bind(reader.user.id)
    .bind(&document)
    .bind(&place.progress)
    .bind(place.percentage)
    .bind(&place.device)
    .bind(&place.device_id)
    .bind(now)
    .execute(&pool)
    .await?;
    if let Some((edition, format)) =
        edition_named(&pool, &naming, &reader.access, &document).await?
    {
        if format != "epub" {
            place_page(&pool, reader.user.id, edition, &place, now).await?;
        }
        let read = crate::reading_history::Place {
            user_id: reader.user.id,
            edition_id: edition,
            device: &place.device_id,
            at_ms: now * 1000,
            progression: place.percentage,
        };
        crate::reading_history::kept(&pool, &read).await?;
    }
    Ok(Json(json!({ "document": document, "timestamp": now })))
}

/// The page file the reader app names page `number` (from 0): `p000.jpg`.
fn page_file(number: i64) -> String {
    format!("p{number:03}.jpg")
}

/// The page number (from 0) of a page file the reader app names.
fn page_number(href: &str) -> Option<i64> {
    let digits = href.strip_prefix('p')?.strip_suffix(".jpg")?;
    let number = digits.parse().ok()?;
    (href == page_file(number)).then_some(number)
}

/// Keeps KOReader's page (from 1) as the person's place in `edition`, a CBZ or PDF, when the
/// edition has that page; a newer place there is kept instead.
async fn place_page(
    pool: &SqlitePool,
    user: i64,
    edition: i64,
    place: &Place,
    now: i64,
) -> Result<(), ApiError> {
    let Some(number) = place
        .progress
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|&page| page >= 1)
        .map(|page| page - 1)
    else {
        return Ok(());
    };
    let has: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM book_pages WHERE edition_id = ? AND number = ?")
            .bind(edition)
            .bind(number)
            .fetch_optional(pool)
            .await?;
    if has.is_none() {
        return Ok(());
    }
    let device = Some(place.device.as_str()).filter(|d| !d.is_empty());
    sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             title, text, device, updated_at)
         VALUES (?, ?, ?, 0, ?, NULL, NULL, ?, ?)
         ON CONFLICT (user_id, edition_id) DO UPDATE SET
             href = excluded.href, progression = excluded.progression,
             total_progression = excluded.total_progression, title = excluded.title,
             text = excluded.text, device = excluded.device, updated_at = excluded.updated_at
         WHERE excluded.updated_at >= book_progress.updated_at",
    )
    .bind(user)
    .bind(edition)
    .bind(page_file(number))
    .bind(place.percentage)
    .bind(device)
    .bind(now * 1000)
    .execute(pool)
    .await?;
    Ok(())
}

/// `GET /api/v1/koreader/syncs/progress/{document}`: the newest place: KOReader's, or the
/// reader app's page in a CBZ or PDF when that's newer; `{}` when there's none.
async fn read(
    State(pool): State<SqlitePool>,
    Extension(naming): Extension<Naming>,
    Extension(reader): Extension<Reader>,
    Path(document): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if !is_document(&document) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "no such document"));
    }
    let document = document.to_ascii_lowercase();
    let kept: Option<(String, f64, String, String, i64)> = sqlx::query_as(
        "SELECT progress, percentage, device, device_id, updated_at FROM koreader_progress
         WHERE user_id = ? AND document = ?",
    )
    .bind(reader.user.id)
    .bind(&document)
    .fetch_optional(&pool)
    .await?;
    let mut answer = kept;
    if let Some((edition, format)) =
        edition_named(&pool, &naming, &reader.access, &document).await?
        && format != "epub"
    {
        let app: Option<(String, f64, Option<String>, i64)> = sqlx::query_as(
            "SELECT href, total_progression, device, updated_at FROM book_progress
             WHERE user_id = ? AND edition_id = ?",
        )
        .bind(reader.user.id)
        .bind(edition)
        .fetch_optional(&pool)
        .await?;
        if let Some((href, total, device, at_ms)) = app
            && let Some(number) = page_number(&href)
            && answer.as_ref().is_none_or(|kept| at_ms / 1000 > kept.4)
        {
            let device = device.unwrap_or_else(|| MELETE.to_owned());
            answer = Some((
                (number + 1).to_string(),
                total,
                device,
                MELETE.to_owned(),
                at_ms / 1000,
            ));
        }
    }
    Ok(Json(match answer {
        Some((progress, percentage, device, device_id, timestamp)) => json!({
            "document": document,
            "progress": progress,
            "percentage": percentage,
            "device": device,
            "device_id": device_id,
            "timestamp": timestamp,
        }),
        None => json!({}),
    }))
}

#[cfg(test)]
mod tests;
