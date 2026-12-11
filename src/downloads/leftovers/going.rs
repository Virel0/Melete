//! Torrents with Melete's label that it no longer follows, removed from Deluge with their data
//! once seeded: as their indexer asks when Melete knows which it was and its seeding is set,
//! else as a private tracker might ask, at the least. Never one without the label, never one
//! added or found within the hour, and never one a download of Melete's follows by then.

use super::*;

/// The least share ratio asked of a torrent whose indexer's seeding Melete doesn't know.
const UNKNOWN_RATIO: f64 = 1.0;
/// The least time seeding asked of such a torrent, in seconds: two weeks.
const UNKNOWN_SEED_SECS: i64 = 14 * 86_400;

/// Removes from Deluge, with their data, the torrents listed as carrying Melete's label that
/// it no longer follows, each once found over an hour ago, added over an hour ago, and seeded
/// as asked; returns how many it removed. Deluge is asked afresh, so one that has lost the
/// label since stays.
pub async fn clear_leftovers(pool: &SqlitePool, deluge: &deluge::Client) -> anyhow::Result<usize> {
    if deluge.label_set_up().await.is_none() {
        return Ok(0);
    }
    let now = unix_now();
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT infohash FROM download_leftovers
         WHERE kind = 'labelled' AND listed_at <= ? ORDER BY infohash",
    )
    .bind(now - GRACE_SECS as i64)
    .fetch_all(pool)
    .await?;
    if found.is_empty() {
        return Ok(0);
    }
    let labelled: HashMap<String, deluge::Status> = deluge
        .labelled()
        .await?
        .into_iter()
        .map(|(hash, status)| (hash.to_ascii_lowercase(), status))
        .collect();
    let general = crate::downloads::Clearing::wait(pool).await?;
    let mut removed = 0;
    for hash in found {
        let Some(status) = labelled.get(&hash) else {
            continue;
        };
        if !status
            .time_added
            .is_some_and(|at| now as f64 - at >= GRACE_SECS)
        {
            continue;
        }
        let Some(goal) = goal(pool, &hash, general).await? else {
            continue;
        };
        if !goal.seeded_enough(status) || followed(pool, &hash).await? {
            continue;
        }
        match deluge.remove(&hash, true).await {
            Ok(true) => {
                sqlx::query("DELETE FROM download_leftovers WHERE infohash = ?")
                    .bind(&hash)
                    .execute(pool)
                    .await?;
                tracing::info!(
                    "removed a torrent with Melete's label that it no longer follows, with its data"
                );
                removed += 1;
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(
                error = %err,
                "couldn't remove a torrent left in Deluge; trying again later"
            ),
        }
    }
    Ok(removed)
}

/// The seeding asked of a torrent left in Deluge: its indexer's, when Melete knows which it
/// came from (its download, or one taken off the list) and that indexer's seeding is set;
/// otherwise a ratio of 1 or two weeks seeding, or the general wait where it asks more. None
/// when the general wait isn't a number: it stays, rather than going too soon.
async fn goal(
    pool: &SqlitePool,
    hash: &str,
    general: Option<crate::downloads::Clearing>,
) -> sqlx::Result<Option<crate::downloads::Clearing>> {
    let known: Option<(Option<String>, Option<f64>, Option<f64>)> = sqlx::query_as(
        "SELECT tracker, seed_ratio, seed_hours FROM indexers
         WHERE id = coalesce(
             (SELECT indexer_id FROM downloads WHERE lower(infohash) = ?1 LIMIT 1),
             (SELECT indexer_id FROM forgotten_torrents WHERE infohash = ?1))",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?;
    if let Some((Some(tracker), ratio, hours)) = known
        && let Some(wait) = crate::downloads::indexer_wait(&tracker, ratio, hours, true)
    {
        return Ok(Some(wait));
    }
    Ok(general.map(|general| crate::downloads::Clearing {
        with_data: true,
        ratio: Some(general.ratio.unwrap_or(0.0).max(UNKNOWN_RATIO)),
        seed_for: Some(general.seed_for.unwrap_or(0).max(UNKNOWN_SEED_SECS)),
    }))
}

/// Whether a download of Melete's follows the torrent now.
async fn followed(pool: &SqlitePool, hash: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM downloads
                        WHERE lower(infohash) = ? AND deluge_removed IS NULL)",
    )
    .bind(hash)
    .fetch_one(pool)
    .await
}
