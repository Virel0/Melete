//! Soulseek downloads nothing comes of: a peer who went away, or whose queue never moves, leaves
//! its files queued for good. One nothing at all has come of for a day makes way for the next
//! source. One with no other source, or partly here, is waited for three days since anything came,
//! then fails, so it's searched for again. Time Melete wasn't following it, or slskd wasn't signed
//! in, doesn't count.

use super::*;

/// How long nothing may come before another source is tried instead.
const PATIENCE: i64 = 24 * 3600;

/// How long nothing may come when there's no other source, or some of it came.
const LONGEST: i64 = 3 * 24 * 3600;

/// Longer than this since a download was last looked at, and it wasn't being followed.
const UNFOLLOWED: i64 = 10 * 60;

/// How long slskd may take to be asked for every file of a download just grabbed.
pub(super) const ASKING_FOR: i64 = 10 * 60;

/// Whether download `id`, now at `progress`, is given up: why, and what happened, as the next
/// source's note says it.
pub(super) async fn given_up(
    pool: &SqlitePool,
    id: i64,
    progress: f64,
    signed_in: bool,
    now: i64,
) -> anyhow::Result<Option<(String, &'static str)>> {
    let (known, moved, added, seen): (f64, Option<i64>, i64, i64) = sqlx::query_as(
        "SELECT progress, progress_at, added_at, updated_at FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    // Some of it came before when was kept, or the clock was set back since.
    let untold = moved.is_none() && known > 0.0;
    let moved = moved.unwrap_or(added);
    if progress > known || untold || moved > now {
        moved_at(pool, id, now).await?;
        return Ok(None);
    }
    let unseen = now - seen;
    if unseen > UNFOLLOWED || !signed_in {
        moved_at(pool, id, (moved + unseen).clamp(moved, now)).await?;
        return Ok(None);
    }
    let waited = now - moved;
    if waited < PATIENCE {
        return Ok(None);
    }
    // Some of it here already: that user does send, and it would be thrown away.
    if waited < LONGEST && (progress > 0.0 || !next_source::another(pool, id).await?) {
        return Ok(None);
    }
    Ok(Some((
        format!("nothing of it came for {} hours", waited / 3600),
        "a Soulseek user sent nothing for a day or more",
    )))
}

/// Counts the wait from `at`.
async fn moved_at(pool: &SqlitePool, id: i64, at: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE downloads SET progress_at = ? WHERE id = ?")
        .bind(at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
