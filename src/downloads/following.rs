//! Asking Deluge how downloads on the seedbox are doing: finished ones completed, long-unlisted
//! ones failed, and since when one has had no seeder (`seedless_since`, for `stalls`).

use super::*;

/// How long a download may be missing from Deluge before it counts as removed: Deluge's
/// daemon lists nothing while it starts, and a wrong daemon may be connected for a while.
pub(super) const MISSING_FOR: i64 = 30 * 60;

/// Asks Deluge how the downloads on the seedbox are doing; marks finished ones completed and
/// ones Deluge hasn't listed for half an hour failed. Returns how many it asked about.
pub async fn refresh(pool: &SqlitePool, deluge: &deluge::Client) -> anyhow::Result<usize> {
    let rows: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT id, infohash, missing_since FROM downloads
         WHERE state = 'downloading' AND source = 'torrent'",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let hashes: Vec<String> = rows.iter().map(|(_, h, _)| h.clone()).collect();
    let statuses = deluge.statuses(&hashes).await?;
    let now = unix_now();
    let mut tx = crate::db::write(pool).await?;
    for (id, hash, missing_since) in &rows {
        // Only downloads still downloading: another step may have moved one on meanwhile.
        match statuses.get(hash) {
            None => {
                let since = missing_since.unwrap_or(now);
                let gone = now - since >= MISSING_FOR;
                sqlx::query(
                    "UPDATE downloads SET state = ?, missing_since = ?, message = ?, updated_at = ?
                     WHERE id = ? AND state = 'downloading'",
                )
                .bind(if gone { "failed" } else { "downloading" })
                .bind(since)
                .bind(if gone {
                    "it was removed from Deluge before it finished"
                } else {
                    "Deluge doesn't list it at the moment"
                })
                .bind(now)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            Some(status) => {
                // Deluge marks a torrent finished even when moving it afterwards failed (the
                // Error state), and while it's still moving it (Moving): its files may be half
                // moved, and where it says they are is where they were.
                let finished =
                    status.is_finished && !matches!(status.state.as_str(), "Error" | "Moving");
                let message = match status.state.as_str() {
                    "Error" => format!("Deluge: {}", status.message),
                    state => state.to_owned(),
                };
                // Progress that went up clears what was said about a stall (see `stalls`); a
                // seeder seen, or progress, clears how long it's been without one.
                sqlx::query(
                    "UPDATE downloads SET state = ?1, progress = ?2, size = ?3, save_path = ?4,
                         name = ?5, files = ?6,
                         message = CASE WHEN ?2 <= progress AND stall_note IS NOT NULL
                                        THEN ?7 || '; ' || stall_note ELSE ?7 END,
                         progress_at = CASE WHEN ?2 > progress THEN ?8 ELSE progress_at END,
                         stall_note = CASE WHEN ?2 > progress THEN NULL ELSE stall_note END,
                         seedless_since = CASE WHEN ?2 > progress OR ?11 = 1 THEN NULL
                                               WHEN ?11 = 0 THEN coalesce(seedless_since, ?8)
                                               ELSE seedless_since END,
                         missing_since = NULL, updated_at = ?8, completed_at = ?9
                     WHERE id = ?10 AND state = 'downloading'",
                )
                .bind(if finished { "completed" } else { "downloading" })
                .bind(if finished {
                    100.0
                } else {
                    status.progress.clamp(0.0, 100.0)
                })
                .bind(status.total_size)
                .bind(&status.save_path)
                .bind(&status.name)
                .bind(serde_json::to_string(&status.files)?)
                .bind(message)
                .bind(now)
                .bind(finished.then_some(now))
                .bind(id)
                .bind(status.seeded())
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(rows.len())
}
