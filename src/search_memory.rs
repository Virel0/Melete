//! Search memory: what each person opens and plays after a search by description, kept to move
//! those titles up the next time the same person searches the same way. It's each person's
//! own: it never changes anyone else's results, never leaves the server and trains nothing.
//! The search itself still decides most of the order: a title moves at most
//! [`MOST_PLACES`] places.

use std::collections::HashMap;

use sqlx::SqlitePool;

use crate::search::comparable;

/// How long a search and what came of it are kept.
pub const KEEP_FOR: i64 = 365 * 86_400;

/// A search nothing was opened from is forgotten after this.
pub const UNOPENED_FOR: i64 = 86_400;

/// How long after a title is opened from a search its plays count for that search.
pub const PLAYS_WITHIN: i64 = 86_400;

/// Played this far in, or to the end, a title was watched, not tried.
pub const WATCHED_SECONDS: f64 = 600.0;

/// Stopped before this far in, and not played again for [`STOPPED_AFTER`], a title counts
/// against the search.
pub const EARLY_SECONDS: f64 = 180.0;

/// How long after the last play a play that stopped early is taken as given up.
pub const STOPPED_AFTER: i64 = 1_800;

/// The most places a title moves, up or down.
pub const MOST_PLACES: i64 = 3;

/// What a search was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Series,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Series => "series",
        }
    }
}

/// Whether search memory is on (`MELETE_SEARCH_MEMORY`); on unless an admin turns it off.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    crate::settings::search_memory(pool).await
}

/// Keeps a search by `user_id` for `phrase` and the titles it answered with, in the order
/// shown; its id. Nothing is kept for a phrase with no words or a search with no results.
pub async fn remember(
    pool: &SqlitePool,
    user_id: i64,
    kind: Kind,
    phrase: &str,
    results: &[i64],
    now: i64,
) -> sqlx::Result<Option<i64>> {
    let phrase = comparable(phrase);
    if phrase.is_empty() || results.is_empty() {
        return Ok(None);
    }
    let mut tx = pool.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO search_memory (user_id, kind, phrase, searched_at) VALUES (?, ?, ?, ?)
         RETURNING id",
    )
    .bind(user_id)
    .bind(kind.as_str())
    .bind(&phrase)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    for (place, title) in results.iter().enumerate() {
        sqlx::query(
            "INSERT OR IGNORE INTO search_memory_results (search_id, title_id, place)
             VALUES (?, ?, ?)",
        )
        .bind(id)
        .bind(title)
        .bind(i64::try_from(place).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Some(id))
}

/// Marks `title_id` opened from `user_id`'s search `search_id`; false when that search isn't
/// theirs or didn't answer with the title. Opening it again keeps the first time.
pub async fn opened(
    pool: &SqlitePool,
    user_id: i64,
    search_id: i64,
    title_id: i64,
    now: i64,
) -> sqlx::Result<bool> {
    let found = sqlx::query(
        "UPDATE search_memory_results SET opened_at = COALESCE(opened_at, ?)
         WHERE search_id = ? AND title_id = ?
           AND search_id IN (SELECT id FROM search_memory WHERE user_id = ?)",
    )
    .bind(now)
    .bind(search_id)
    .bind(title_id)
    .bind(user_id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(found > 0)
}

/// After `user_id` reports reaching `position` in `file_id` (`finished` at its end): each
/// title of theirs opened from a search in the last [`PLAYS_WITHIN`] that the file belongs to
/// keeps the furthest it was played and when.
pub async fn played(
    pool: &SqlitePool,
    user_id: i64,
    file_id: i64,
    position: f64,
    finished: bool,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE search_memory_results SET
             furthest_seconds = MAX(COALESCE(furthest_seconds, 0), ?1),
             finished = MAX(finished, ?2),
             last_played_at = ?3
         WHERE opened_at >= ?3 - ?4
           AND EXISTS (
               SELECT 1 FROM search_memory s JOIN media_files f ON f.id = ?5
               WHERE s.id = search_id AND s.user_id = ?6
                 AND ((s.kind = 'movie' AND f.movie_id = title_id)
                      OR (s.kind = 'series' AND f.series_id = title_id)))",
    )
    .bind(position)
    .bind(finished)
    .bind(now)
    .bind(PLAYS_WITHIN)
    .bind(file_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// What one title opened from a search says about it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    pub place: i64,
    pub furthest_seconds: Option<f64>,
    pub finished: bool,
    pub last_played_at: Option<i64>,
}

/// How much an opened title counts for the search: opened 1, played 2, watched 3, and given up
/// early -1; half as much when it was the first result, since people open whatever is first.
pub fn weight(outcome: &Outcome, now: i64) -> f64 {
    let base = match outcome.furthest_seconds {
        None => 1.0,
        Some(furthest) if outcome.finished || furthest >= WATCHED_SECONDS => 3.0,
        Some(furthest)
            if furthest < EARLY_SECONDS
                && outcome
                    .last_played_at
                    .is_some_and(|at| now - at >= STOPPED_AFTER) =>
        {
            -1.0
        }
        Some(_) => 2.0,
    };
    if outcome.place == 0 { base / 2.0 } else { base }
}

/// An opened result of a past search.
#[derive(sqlx::FromRow)]
struct Row {
    title_id: i64,
    place: i64,
    furthest_seconds: Option<f64>,
    finished: bool,
    last_played_at: Option<i64>,
}

/// How many places each title moves for `user_id`'s search for `phrase` (up when positive),
/// from what they opened and played after the same search in the last [`KEEP_FOR`].
pub async fn lifts(
    pool: &SqlitePool,
    user_id: i64,
    kind: Kind,
    phrase: &str,
    now: i64,
) -> sqlx::Result<HashMap<i64, i64>> {
    let phrase = comparable(phrase);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.title_id, r.place, r.furthest_seconds, r.finished, r.last_played_at
         FROM search_memory_results r JOIN search_memory s ON s.id = r.search_id
         WHERE s.user_id = ? AND s.kind = ? AND s.phrase = ? AND s.searched_at >= ?
           AND r.opened_at IS NOT NULL",
    )
    .bind(user_id)
    .bind(kind.as_str())
    .bind(&phrase)
    .bind(now - KEEP_FOR)
    .fetch_all(pool)
    .await?;
    let mut totals: HashMap<i64, f64> = HashMap::new();
    for row in rows {
        let outcome = Outcome {
            place: row.place,
            furthest_seconds: row.furthest_seconds,
            finished: row.finished,
            last_played_at: row.last_played_at,
        };
        *totals.entry(row.title_id).or_default() += weight(&outcome, now);
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "rounded and clamped to a few places"
    )]
    let lifts = totals
        .into_iter()
        .map(|(title, total)| {
            let places = total.round().clamp(-MOST_PLACES as f64, MOST_PLACES as f64) as i64;
            (title, places)
        })
        .filter(|(_, places)| *places != 0)
        .collect();
    Ok(lifts)
}

/// The order to show `titles` in, as places in it, each moved by its lift; titles that tie
/// keep the search's order.
pub fn reorder(titles: &[i64], lifts: &HashMap<i64, i64>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..titles.len()).collect();
    let at = |i: usize| {
        let lift = titles
            .get(i)
            .and_then(|t| lifts.get(t))
            .copied()
            .unwrap_or(0);
        // Moved up by its lift; ahead of the titles it now ties with.
        (i64::try_from(i).unwrap_or(i64::MAX) - lift, -lift.signum())
    };
    order.sort_by_key(|&i| (at(i), i));
    order
}

/// Forgets everything `user_id` searched and picked.
pub async fn forget(pool: &SqlitePool, user_id: i64) -> sqlx::Result<u64> {
    Ok(sqlx::query("DELETE FROM search_memory WHERE user_id = ?")
        .bind(user_id)
        .execute(pool)
        .await?
        .rows_affected())
}

/// Forgets searches past [`KEEP_FOR`], those nothing was opened from past [`UNOPENED_FOR`],
/// and every search while search memory is off; how many went.
pub async fn prune(pool: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    if !on(pool).await? {
        return Ok(sqlx::query("DELETE FROM search_memory")
            .execute(pool)
            .await?
            .rows_affected());
    }
    Ok(sqlx::query(
        "DELETE FROM search_memory WHERE searched_at < ?
            OR (searched_at < ? AND NOT EXISTS (
                SELECT 1 FROM search_memory_results r
                WHERE r.search_id = search_memory.id AND r.opened_at IS NOT NULL))",
    )
    .bind(now - KEEP_FOR)
    .bind(now - UNOPENED_FOR)
    .execute(pool)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests;
