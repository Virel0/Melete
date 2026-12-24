//! Each person's sittings with a book, comic or audiobook, with their dates: when, how long and
//! how far. Written from the places reader apps already keep (`crate::api::books`) and KOReader
//! syncs (`crate::api::koreader`), for the stats and yearly recap to come.
//!
//! Reading has no clock of its own, so it counts the time between one page and the next, up to
//! [`LONGEST_PAGE_MS`]: a book left open adds no more. An audiobook counts as a video does: the
//! time that passed or how far it moved, whichever is less.

use sqlx::SqlitePool;

use crate::own_history::kept_from;

/// Places further apart than this are two sittings.
const APART_MS: i64 = 30 * 60 * 1000;
/// The most one page counts for.
const LONGEST_PAGE_MS: i64 = 5 * 60 * 1000;

/// A sitting of person ?1 with edition ?2 on device ?3 that a place kept at ?4 belongs to: also
/// one it's already past, so a place sent again or late never counts twice. Never one from
/// before they last turned their history on (?6).
fn sitting() -> String {
    format!(
        "SELECT max(id) FROM reading_history
         WHERE user_id = ?1 AND edition_id = ?2 AND device = ?3
             AND ?4 BETWEEN started_at AND last_at + {APART_MS} AND last_at >= ?6"
    )
}

/// A place a device kept.
pub struct Place<'a> {
    pub user_id: i64,
    pub edition_id: i64,
    pub device: &'a str,
    /// Milliseconds since the epoch.
    pub at_ms: i64,
    /// Through the whole edition, 0 to 1.
    pub progression: f64,
}

/// Moves the sitting on, or starts one. The same place again changes nothing, so a device that
/// repeats itself while a page is open neither adds time nor loses the page's own. Nothing for
/// someone who keeps no history, nor for what they read while they didn't.
pub async fn kept(pool: &SqlitePool, p: &Place<'_>) -> sqlx::Result<()> {
    let from = match kept_from(pool, p.user_id).await? {
        Some(from) if p.at_ms >= from => from,
        _ => return Ok(()),
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE reading_history SET
             read_ms = read_ms + coalesce(
                 (SELECT max(0, min(?4 - last_at,
                      CAST(1000 * e.duration_seconds * (?5 - progression) AS INTEGER)))
                  FROM book_editions e WHERE e.id = ?2 AND e.duration_seconds IS NOT NULL),
                 min(?4 - last_at, {LONGEST_PAGE_MS})),
             last_at = ?4,
             progression = ?5,
             furthest = max(furthest, ?5)
         WHERE id = ({}) AND ?4 > last_at AND ?5 <> progression",
        sitting()
    )))
    .bind(p.user_id)
    .bind(p.edition_id)
    .bind(p.device)
    .bind(p.at_ms)
    .bind(p.progression)
    .bind(from)
    .execute(pool)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at, last_at,
             read_ms, from_progression, progression, furthest)
         SELECT ?1, e.id, e.work_id, ?3, ?4, ?4, 0, ?5, ?5, ?5 FROM book_editions e
         WHERE e.id = ?2 AND ({}) IS NULL",
        sitting()
    )))
    .bind(p.user_id)
    .bind(p.edition_id)
    .bind(p.device)
    .bind(p.at_ms)
    .bind(p.progression)
    .bind(from)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
