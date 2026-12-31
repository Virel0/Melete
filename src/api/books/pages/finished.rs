//! Marking books, comics and audiobooks read, or not read, by hand: ones read before they were
//! here, say. It's the person's place in each, put at its end or back at its start, so every
//! device they read on follows it as it does any newer place. It isn't a sitting: nothing is
//! written in their reading history, and their stats don't count it as time spent.

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::{Extension, Json};
use serde::Deserialize;
use sqlx::SqliteConnection;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::progress::{Place, bad, places};
use super::text::chapter_file;
use super::{Pages, SERVED, listen, not_found, page_file};

/// Editions marked at once at most: a long series' every volume.
const MOST: usize = 500;

/// `PUT /api/v1/books/read`'s body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::api::books) struct Marked {
    /// Editions, by the ids the library lists.
    editions: Vec<String>,
    /// Read, or not read.
    read: bool,
}

/// An edition to mark, with its last chapter, page or part.
#[derive(sqlx::FromRow)]
struct Ends {
    id: i64,
    format: String,
    rel_path: String,
    chapter: Option<i64>,
    page: Option<i64>,
    part: Option<i64>,
}

/// The resource an edition begins or ends with, as its manifest names it.
async fn end(conn: &mut SqliteConnection, edition: &Ends, last: bool) -> Result<String, ApiError> {
    let number = |last_one: Option<i64>| {
        let n = if last { last_one.unwrap_or(0) } else { 0 };
        usize::try_from(n).unwrap_or(0)
    };
    if edition.format == "epub" {
        return Ok(chapter_file(number(edition.chapter)));
    }
    if !listen::is_audio(&edition.format) {
        return Ok(page_file(number(edition.page)));
    }
    let number = number(edition.part);
    let name: Option<String> =
        sqlx::query_scalar("SELECT name FROM book_audio_parts WHERE edition_id = ? AND number = ?")
            .bind(edition.id)
            .bind(i64::try_from(number).unwrap_or(0))
            .fetch_optional(conn)
            .await?;
    // A part without a name is the edition's own file.
    let file = name
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| edition.rel_path.clone());
    Ok(listen::part_file(number, &file))
}

/// `PUT /api/v1/books/read`: marks editions read or not read for whoever asks, all or none:
/// a 404, with nothing marked, when one isn't theirs to see. Answers their places in them now.
pub(in crate::api::books) async fn mark(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    body: Result<Json<Marked>, JsonRejection>,
) -> Result<Json<Vec<Place>>, ApiError> {
    let Json(asked) = body.map_err(|err| ApiError::new(err.status(), err.body_text()))?;
    let mut ids: Vec<i64> = asked
        .editions
        .iter()
        .map(|id| id.parse().map_err(|_| not_found()))
        .collect::<Result<_, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() || ids.len() > MOST {
        return Err(bad("mark 1 to 500 editions at once"));
    }
    let listed = serde_json::to_string(&ids)?;
    let mut tx = crate::db::write(&state.pool).await?;
    let editions: Vec<Ends> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.format, e.rel_path,
             (SELECT max(number) FROM book_chapters c WHERE c.edition_id = e.id) AS chapter,
             (SELECT max(number) FROM book_pages p WHERE p.edition_id = e.id) AS page,
             (SELECT max(number) FROM book_audio_parts a WHERE a.edition_id = e.id) AS part
         FROM book_editions e JOIN libraries l ON l.id = e.library_id
         WHERE e.id IN (SELECT value FROM json_each(?)) AND e.missing_since IS NULL
           AND e.drm = 0 AND e.read_error IS NULL AND {SERVED} AND {}",
        current.access.edition_sql("e")
    )))
    .bind(&listed)
    .fetch_all(&mut *tx)
    .await?;
    if editions.len() != ids.len() {
        return Err(not_found());
    }
    let at = if asked.read { 1.0 } else { 0.0 };
    let now = crate::db::unix_now() * 1000;
    for edition in &editions {
        let href = end(&mut tx, edition, asked.read).await?;
        // Newer than the place kept, even one from a device whose clock is a little ahead.
        sqlx::query(
            "INSERT INTO book_progress (user_id, edition_id, href, progression,
                 total_progression, title, text, device, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4, NULL, NULL, NULL, ?5)
             ON CONFLICT (user_id, edition_id) DO UPDATE SET
                 href = excluded.href, progression = excluded.progression,
                 total_progression = excluded.total_progression, title = NULL, text = NULL,
                 device = NULL, updated_at = max(excluded.updated_at, book_progress.updated_at + 1)",
        )
        .bind(current.user.id)
        .bind(edition.id)
        .bind(href)
        .bind(at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(places(&state.pool, &current, Some(&listed)).await?))
}
