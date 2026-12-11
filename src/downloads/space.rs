//! Watching the room on the download server: Deluge's free space on the disk Melete downloads
//! to, checked each minute against the level an admin sets. Below it, admins are alerted once,
//! new grabs wait, and Melete's own torrents already in the library are removed from Deluge
//! with their data, oldest first, until enough is freed. Nothing is watched until a level is
//! set.

use super::*;

/// The room to keep free on the download server, in GB (`MELETE_DELUGE_MIN_FREE_GB`).
pub const MIN_FREE_SETTING: &str = "MELETE_DELUGE_MIN_FREE_GB";

const GB: f64 = 1e9;

/// The level as the setting says, in bytes; None when it isn't set, or isn't a number, rather
/// than holding grabs or removing torrents by a mistake.
pub async fn min_free(pool: &SqlitePool) -> sqlx::Result<Option<i64>> {
    let Some(set) = crate::settings::value(pool, MIN_FREE_SETTING).await? else {
        return Ok(None);
    };
    if set.trim().is_empty() {
        return Ok(None);
    }
    match set.trim().parse::<f64>() {
        Ok(gb) if gb.is_finite() && gb > 0.0 => Ok(Some((gb * GB) as i64)),
        _ => {
            tracing::warn!(
                setting = MIN_FREE_SETTING,
                "isn't a number of GB; the download server's room isn't watched until it is"
            );
            Ok(None)
        }
    }
}

/// Whether new grabs wait: a level is set and the download server was under it at the latest
/// check.
pub async fn low_on_room(pool: &SqlitePool) -> sqlx::Result<bool> {
    if min_free(pool).await?.is_none() {
        return Ok(false);
    }
    let low: Option<bool> =
        sqlx::query_scalar("SELECT low_since IS NOT NULL FROM download_space WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    Ok(low.unwrap_or(false))
}

/// Checks the download server's room against the level set; returns how many torrents it
/// removed to make room. Deluge not saying how much room there is changes nothing.
pub async fn watch_room(pool: &SqlitePool, pipeline: &Pipeline) -> anyhow::Result<usize> {
    let Some(level) = min_free(pool).await? else {
        sqlx::query("UPDATE download_space SET low_since = NULL WHERE id = 1")
            .execute(pool)
            .await?;
        return Ok(0);
    };
    let folder = folder(pool, pipeline.seedbox.as_ref()).await?;
    let Some(free) = pipeline.deluge.free_space(folder.as_deref()).await? else {
        tracing::warn!("Deluge can't say how much room its download folder has");
        return Ok(0);
    };
    let now = unix_now();
    let was_low: Option<Option<i64>> =
        sqlx::query_scalar("SELECT low_since FROM download_space WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    let was_low = was_low.flatten().is_some();
    let low = free < level;
    sqlx::query(
        "INSERT INTO download_space (id, free_bytes, level_bytes, checked_at, low_since)
         VALUES (1, ?1, ?2, ?3, CASE WHEN ?4 THEN ?3 END)
         ON CONFLICT (id) DO UPDATE SET free_bytes = ?1, level_bytes = ?2, checked_at = ?3,
             low_since = CASE WHEN ?4 THEN coalesce(low_since, ?3) END",
    )
    .bind(free)
    .bind(level)
    .bind(now)
    .bind(low)
    .execute(pool)
    .await?;
    if !low {
        if was_low {
            crate::alerts::send(pool, &room_alert(free, level, false)).await;
        }
        return Ok(0);
    }
    if !was_low {
        crate::alerts::send(pool, &room_alert(free, level, true)).await;
    }
    make_room(pool, &pipeline.deluge, level - free).await
}

/// What admins are told when the download server goes under the level, or back over it.
fn room_alert(free: i64, level: i64, low: bool) -> crate::alerts::Alert {
    let (free, level) = (gb(free), gb(level));
    if low {
        crate::alerts::Alert {
            title: "The download server is low on room".into(),
            message: format!(
                "The download server has {free} GB free, under the {level} GB to keep. New grabs wait, and Melete removes its own torrents already in the library, with their data, oldest first, until there's room."
            ),
        }
    } else {
        crate::alerts::Alert {
            title: "The download server has room again".into(),
            message: format!(
                "The download server has {free} GB free, over the {level} GB to keep. Grabs go ahead again."
            ),
        }
    }
}

/// Bytes in GB, to one decimal place.
fn gb(bytes: i64) -> String {
    format!("{:.1}", bytes as f64 / GB)
}

/// Removes Melete's own imported torrents from Deluge with their data, oldest first, until
/// about `needed` bytes are freed; returns how many. Only torrents Melete added, only once
/// everything they brought is in the library, and never one still short of the seeding asked
/// for (a ratio or time set for trackers that want it).
async fn make_room(
    pool: &SqlitePool,
    deluge: &deluge::Client,
    needed: i64,
) -> anyhow::Result<usize> {
    let wait = Clearing::wait(pool).await?;
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, infohash FROM downloads
         WHERE source = 'torrent' AND state = 'imported' AND added_here = 1
           AND deluge_removed IS NULL AND infohash IS NOT NULL
         ORDER BY coalesce(completed_at, added_at), id",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let hashes: Vec<String> = rows.iter().map(|(_, h)| h.clone()).collect();
    let statuses = deluge.statuses(&hashes).await?;
    let (mut freed, mut removed) = (0, 0);
    for (id, hash) in rows {
        if freed >= needed {
            break;
        }
        let Some(status) = statuses.get(&hash) else {
            continue;
        };
        if !wait.is_some_and(|w| w.seeded_enough(status)) {
            continue;
        }
        match deluge.remove(&hash, true).await {
            Ok(true) => {
                if mark(pool, id, "with_data").await? {
                    tracing::info!(
                        download = id,
                        "removed an imported torrent with its data to make room"
                    );
                    freed += status.total_size.max(0);
                    removed += 1;
                }
            }
            Ok(false) => {
                mark(pool, id, "gone").await?;
            }
            Err(err) => tracing::warn!(
                download = id,
                error = %err,
                "couldn't remove an imported torrent to make room; trying again later"
            ),
        }
    }
    Ok(removed)
}

/// What admin health says while the download server is under the level.
pub async fn room_finding(pool: &SqlitePool) -> sqlx::Result<Option<crate::admin_health::Finding>> {
    if !low_on_room(pool).await? {
        return Ok(None);
    }
    let row: Option<(i64, i64)> =
        sqlx::query_as("SELECT free_bytes, level_bytes FROM download_space WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(free, level)| crate::admin_health::Finding {
        level: crate::admin_health::Level::Problem,
        code: "download_server_low",
        message: format!(
            "The download server has {} GB free, under the {} GB to keep: new grabs wait, and Melete removes its own torrents already in the library, oldest first, until there's room.",
            gb(free),
            gb(level)
        ),
        count: 0,
        id: None,
    }))
}

#[cfg(test)]
mod tests;
