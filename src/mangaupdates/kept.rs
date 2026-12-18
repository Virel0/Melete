//! The series MangaUpdates told of, as kept: what a search listed, and what a series' own page
//! said once it was asked for.

use sqlx::SqlitePool;

use super::{Details, Found};

/// How long a series no request or wanted comic names is kept after it was last listed, in
/// seconds.
pub const KEPT_FOR: i64 = 30 * 24 * 3600;
/// How long what a series' page said is believed before it's looked up again, in seconds.
pub const DETAILS_FOR: i64 = 7 * 24 * 3600;

/// A series as kept.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Kept {
    pub id: i64,
    pub title: String,
    pub kind: Option<String>,
    pub year: Option<i64>,
    pub volumes: Option<i64>,
    pub complete: Option<bool>,
    pub coloured_id: Option<i64>,
    pub coloured_title: Option<String>,
    /// When its page was last read; None when it never was.
    pub details_at: Option<i64>,
}

/// Keeps the series a search found, as listed `now`, and forgets those nothing names that
/// nothing has listed for [`KEPT_FOR`].
pub async fn keep_found(pool: &SqlitePool, found: &[Found], now: i64) -> anyhow::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    for series in found {
        sqlx::query(
            "INSERT INTO mangaupdates_series (id, title, kind, year, seen_at) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET title = excluded.title, kind = excluded.kind,
                 year = excluded.year, seen_at = excluded.seen_at",
        )
        .bind(series.id)
        .bind(&series.title)
        .bind(&series.kind)
        .bind(series.year)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "DELETE FROM mangaupdates_series WHERE seen_at < ?
           AND id NOT IN (SELECT mu_series_id FROM requests WHERE mu_series_id IS NOT NULL)
           AND id NOT IN (SELECT mu_series_id FROM wanted_comics WHERE mu_series_id IS NOT NULL)",
    )
    .bind(now - KEPT_FOR)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Keeps what series `details.id`'s page said `now`; its coloured edition is kept beside it,
/// as a series of its own of the same kind.
pub async fn keep_details(pool: &SqlitePool, details: &Details, now: i64) -> anyhow::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    sqlx::query(
        "UPDATE mangaupdates_series SET title = ?, volumes = ?, complete = ?, coloured_id = ?,
             coloured_title = ?, details_at = ?
         WHERE id = ?",
    )
    .bind(&details.title)
    .bind(details.volumes)
    .bind(details.complete)
    .bind(details.coloured.as_ref().map(|c| c.0))
    .bind(details.coloured.as_ref().map(|c| &c.1))
    .bind(now)
    .bind(details.id)
    .execute(&mut *tx)
    .await?;
    if let Some((id, title)) = &details.coloured {
        sqlx::query(
            "INSERT INTO mangaupdates_series (id, title, kind, year, seen_at)
             SELECT ?, ?, kind, year, seen_at FROM mangaupdates_series WHERE id = ?
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(title)
        .bind(details.id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Series `id` as kept; None when no search listed it lately.
pub async fn kept(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Kept>> {
    sqlx::query_as(
        "SELECT id, title, kind, year, volumes, complete, coloured_id, coloured_title, details_at
         FROM mangaupdates_series WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Reads series `id`'s page again when it's kept and what it said is older than
/// [`DETAILS_FOR`] (or was never read). A failure is logged and what's kept stays as it was:
/// the request goes ahead with what's known.
pub async fn refresh(
    pool: &SqlitePool,
    client: &super::Client,
    id: i64,
    now: i64,
) -> anyhow::Result<()> {
    let Some(series) = kept(pool, id).await? else {
        return Ok(());
    };
    if series.details_at.is_some_and(|at| at > now - DETAILS_FOR) {
        return Ok(());
    }
    match client.details(id).await {
        Ok(details) => keep_details(pool, &details, now).await,
        Err(err) => {
            tracing::warn!(
                series = id,
                "couldn't read the series on MangaUpdates: {err}"
            );
            Ok(())
        }
    }
}
