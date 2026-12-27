//! Each person's say over their own viewing and reading history (`crate::watch_history`,
//! `crate::reading_history`): whether it's kept, and deleting it one by one, by date
//! or whole. Listens have
//! their own (`crate::plays`).

use serde::Serialize;
use sqlx::{SqliteExecutor, SqlitePool};

/// What's kept of someone's own.
#[derive(Debug, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Kept {
    /// Whether new viewings and sittings are kept.
    pub keeping: bool,
    pub viewings: i64,
    pub sittings: i64,
    /// When the oldest began, in Unix seconds.
    pub since: Option<i64>,
}

pub async fn kept(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Kept> {
    sqlx::query_as(
        "SELECT coalesce((SELECT keeping FROM own_history WHERE user_id = ?1), 1) AS keeping,
             (SELECT count(*) FROM watch_history WHERE user_id = ?1) AS viewings,
             (SELECT count(*) FROM reading_history WHERE user_id = ?1) AS sittings,
             (SELECT min(at) / 1000 FROM (
                  SELECT min(started_at) AS at FROM watch_history WHERE user_id = ?1
                  UNION ALL SELECT min(started_at) FROM reading_history WHERE user_id = ?1
              )) AS since",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

/// From when on someone's history is kept, in milliseconds since the epoch: 0 for one who has
/// never turned it off, none while it's off.
pub async fn kept_from(db: impl SqliteExecutor<'_>, user_id: i64) -> sqlx::Result<Option<i64>> {
    let chosen: Option<(bool, i64)> =
        sqlx::query_as("SELECT keeping, changed_at FROM own_history WHERE user_id = ?")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(match chosen {
        None => Some(0),
        Some((true, at)) => Some(at),
        Some((false, _)) => None,
    })
}

/// Turns keeping on or off; what's there already stays. Choosing what's chosen changes nothing.
pub async fn keep(pool: &SqlitePool, user_id: i64, keeping: bool, now_ms: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO own_history (user_id, keeping, changed_at)
         SELECT ?1, ?2, ?3
         WHERE coalesce((SELECT keeping FROM own_history WHERE user_id = ?1), 1) <> ?2
         ON CONFLICT (user_id) DO UPDATE SET keeping = excluded.keeping,
             changed_at = excluded.changed_at",
    )
    .bind(user_id)
    .bind(keeping)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes someone's viewings and sittings begun from the first time (on or after it) until the
/// second (before it), in milliseconds since the epoch; both open is every one. Where they are
/// in each file and book stays. Returns how many went.
pub async fn forget(
    pool: &SqlitePool,
    user_id: i64,
    from: Option<i64>,
    to: Option<i64>,
) -> sqlx::Result<u64> {
    let mut tx = crate::db::write(pool).await?;
    let mut gone = 0;
    for sql in [
        "DELETE FROM watch_history WHERE user_id = ?1
             AND (?2 IS NULL OR started_at >= ?2) AND (?3 IS NULL OR started_at < ?3)",
        "DELETE FROM reading_history WHERE user_id = ?1
             AND (?2 IS NULL OR started_at >= ?2) AND (?3 IS NULL OR started_at < ?3)",
    ] {
        gone += sqlx::query(sql)
            .bind(user_id)
            .bind(from)
            .bind(to)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    Ok(gone)
}

/// Deletes one of someone's viewings; whether there was one. One still being watched goes on
/// as a new viewing, with only the time from then.
pub async fn forget_viewing(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<bool> {
    let sql = "DELETE FROM watch_history WHERE user_id = ? AND id = ?";
    let gone = sqlx::query(sql)
        .bind(user_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(gone.rows_affected() > 0)
}

/// Deletes one of someone's sittings with a book, as [`forget_viewing`] does a viewing.
pub async fn forget_sitting(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<bool> {
    let sql = "DELETE FROM reading_history WHERE user_id = ? AND id = ?";
    let gone = sqlx::query(sql)
        .bind(user_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(gone.rows_affected() > 0)
}
