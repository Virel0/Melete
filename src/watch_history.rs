//! Each person's viewings, with their dates: when they watched what, for how long, and whether
//! they finished. Written from the progress players already report (`crate::api::playback`),
//! for the stats and yearly recap to come.
//!
//! Time counts what was really played. Between two reports that's the time that passed or how
//! far the video moved, whichever is less: a player left paused adds nothing, nor does skipping
//! ahead. One viewing never counts more than the file's length.

use sqlx::SqlitePool;

use crate::own_history::kept_from;

/// Reports further apart than this are two viewings.
const APART_MS: i64 = 30 * 60 * 1000;
/// A finished viewing reported this near the start (a fraction of its length) is a new one.
const OVER_AGAIN: f64 = 0.1;
/// The longest a file without a known length counts, in seconds: the most a position may be.
const LONGEST: f64 = 604_800.0;

/// The viewing a report belongs to: this device's latest of the file, unless it's too long ago
/// or was finished and has started over, or they've since turned their history off and on.
/// Binds: ?1 user, ?2 file, ?3 device, ?4 now, ?5 position, ?6 length, ?10 kept from.
fn open() -> String {
    format!(
        "SELECT id FROM watch_history
         WHERE id = (SELECT max(id) FROM watch_history
                     WHERE user_id = ?1 AND file_id = ?2 AND token_id = ?3)
             AND last_at >= max(?10, ?4 - {APART_MS})
             AND NOT (finished AND ?5 < {OVER_AGAIN} * coalesce(?6, duration_seconds, 0))"
    )
}

/// A player's report of where it is.
pub struct Report<'a> {
    pub user_id: i64,
    pub token_id: i64,
    pub file_id: i64,
    /// The lasting party it's watched with.
    pub party_id: Option<i64>,
    pub position: f64,
    pub duration: Option<f64>,
    /// Whether the file now counts as watched.
    pub finished: bool,
    /// Where this play set off from: the saved position, or the start.
    pub from: f64,
    pub audio_language: Option<&'a str>,
}

/// Moves the device's viewing on, or starts one; nothing for someone who keeps no history.
pub async fn report(pool: &SqlitePool, r: &Report<'_>, now_ms: i64) -> sqlx::Result<()> {
    let Some(kept_from) = kept_from(pool, r.user_id).await? else {
        return Ok(());
    };
    let moved = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE watch_history SET
             played_ms = max(played_ms, min(
                 CAST(1000 * coalesce(?6, duration_seconds, {LONGEST}) AS INTEGER),
                 played_ms + max(0, min(?4 - last_at,
                     CAST(1000 * (?5 - position_seconds) AS INTEGER))))),
             position_seconds = ?5,
             duration_seconds = coalesce(?6, duration_seconds),
             last_at = max(last_at, ?4),
             finished = max(finished, ?7),
             party_id = coalesce(?8, party_id),
             audio_language = coalesce(?9, audio_language)
         WHERE id = ({})",
        open()
    )))
    .bind(r.user_id)
    .bind(r.file_id)
    .bind(r.token_id)
    .bind(now_ms)
    .bind(r.position)
    .bind(r.duration)
    .bind(r.finished)
    .bind(r.party_id)
    .bind(r.audio_language)
    .bind(kept_from)
    .execute(pool)
    .await?
    .rows_affected();
    if moved > 0 {
        return Ok(());
    }
    // A player's first report comes some seconds in, or only as it stops: what it played since
    // it asked for its stream link counts too. Without a link there's no telling.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO watch_history (user_id, file_id, movie_id, series_id, season, episode,
             episode_end, token_id, party_id, started_at, last_at, played_ms, position_seconds,
             duration_seconds, finished, audio_language)
         SELECT ?1, f.id, f.movie_id, f.series_id, f.season, f.episode, f.episode_end, ?3, ?8,
             ?4 - f.played, ?4, f.played, ?5, ?6, ?7, ?9
         FROM (SELECT m.*, max(0, min(
                   CAST(1000 * (?5 - ?11) AS INTEGER),
                   CAST(1000 * coalesce(?6, {LONGEST}) AS INTEGER),
                   ?4 - max(?10, 1000 * coalesce(
                       (SELECT max(s.created_at) FROM play_sessions s
                        WHERE s.token_id = ?3 AND s.file_id = ?2), ?4 / 1000 + 1))
               )) AS played
               FROM media_files m WHERE m.id = ?2) f
         WHERE NOT EXISTS ({})",
        open()
    )))
    .bind(r.user_id)
    .bind(r.file_id)
    .bind(r.token_id)
    .bind(now_ms)
    .bind(r.position)
    .bind(r.duration)
    .bind(r.finished)
    .bind(r.party_id)
    .bind(r.audio_language)
    .bind(kept_from)
    .bind(r.from)
    .execute(pool)
    .await?;
    Ok(())
}

/// Records files marked watched by hand: watched now, with no time. `files` picks them as
/// `f`; those already watched aren't viewed again. Marking unwatched takes the marks back
/// (never what was really played). Someone who keeps no history gets no entry. Call it before
/// the marking itself.
pub async fn by_hand(
    conn: &mut sqlx::SqliteConnection,
    user_id: i64,
    file_ids: &[i64],
    watched: bool,
    now_ms: i64,
) -> sqlx::Result<()> {
    if watched && kept_from(&mut *conn, user_id).await?.is_none() {
        return Ok(());
    }
    let files = serde_json::to_string(file_ids).unwrap_or_default();
    let sql = if watched {
        "INSERT INTO watch_history (user_id, file_id, movie_id, series_id, season, episode,
             episode_end, started_at, last_at, played_ms, position_seconds, finished, by_hand)
         SELECT ?1, f.id, f.movie_id, f.series_id, f.season, f.episode, f.episode_end, ?3, ?3,
             0, 0, 1, 1
         FROM media_files f WHERE f.id IN (SELECT value FROM json_each(?2))
             AND NOT EXISTS (SELECT 1 FROM playback_progress p
                             WHERE p.user_id = ?1 AND p.file_id = f.id AND p.watched)"
    } else {
        "DELETE FROM watch_history WHERE user_id = ?1 AND by_hand
             AND file_id IN (SELECT value FROM json_each(?2)) AND ?3 IS NOT NULL"
    };
    sqlx::query(sql)
        .bind(user_id)
        .bind(files)
        .bind(now_ms)
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
