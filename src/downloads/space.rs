//! Watching the room on the download server: Deluge's free space on the disk Melete downloads
//! to, checked each minute against the level an admin sets. Below it, admins are alerted once,
//! new grabs wait, and Melete's own torrents already in the library are removed from Deluge
//! with their data, oldest first, until enough is freed. Nothing is watched until a level is
//! set.

use super::*;

/// The room to keep free on the download server, in GB (`MELETE_DELUGE_MIN_FREE_GB`).
pub const MIN_FREE_SETTING: &str = "MELETE_DELUGE_MIN_FREE_GB";
/// Whether low room may cut seeding short (`MELETE_DELUGE_ROOM_CUTS_SEEDING`): "on", or off,
/// the default.
pub const CUTS_SEEDING_SETTING: &str = "MELETE_DELUGE_ROOM_CUTS_SEEDING";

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

/// An imported torrent that could make room: its download, hash, and its indexer's seeding.
type Room = (i64, String, Option<String>, Option<f64>, Option<f64>);

/// A torrent still short of its seeding: its download, hash, how far toward its goal it is
/// (see [`Clearing::progress`]), and its size.
type Short = (i64, String, f64, i64);

/// Removes Melete's own imported torrents from Deluge with their data, oldest first, until
/// about `needed` bytes are freed; returns how many. Only torrents Melete added, only once
/// everything they brought is in the library, and never one still short of the seeding asked
/// for: its indexer's when that's set (a private tracker's ratio or hours), else the general
/// ratio or time set for trackers that want it, or a private tracker's at the least when an
/// admin chose that for trackers of unknown type. When that isn't enough and an admin let low
/// room cut seeding short, those still seeding go too, closest to their goal first.
async fn make_room(
    pool: &SqlitePool,
    deluge: &deluge::Client,
    needed: i64,
) -> anyhow::Result<usize> {
    let general = Clearing::wait(pool).await?;
    let unknown = if unknown_as_private(pool).await? {
        general.map(Clearing::as_private)
    } else {
        general
    };
    let cuts_seeding = crate::settings::value(pool, CUTS_SEEDING_SETTING)
        .await?
        .as_deref()
        == Some("on");
    let rows: Vec<Room> = sqlx::query_as(
        "SELECT d.id, d.infohash, i.tracker, i.seed_ratio, i.seed_hours
         FROM downloads d LEFT JOIN indexers i ON i.id = d.indexer_id
         WHERE d.source = 'torrent' AND d.state = 'imported' AND d.added_here = 1
           AND d.deluge_removed IS NULL AND d.infohash IS NOT NULL
         ORDER BY coalesce(d.completed_at, d.added_at), d.id",
    )
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let hashes: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
    let statuses = deluge.statuses(&hashes).await?;
    let (mut freed, mut removed) = (0, 0);
    let mut short: Vec<Short> = Vec::new();
    for (id, hash, tracker, ratio, hours) in rows {
        if freed >= needed {
            break;
        }
        let Some(status) = statuses.get(&hash) else {
            continue;
        };
        // Its indexer's seeding when that's set, else as asked for trackers of unknown type.
        let wait = match tracker.as_deref() {
            Some(tracker) => indexer_wait(tracker, ratio, hours, true),
            None => unknown,
        };
        match wait {
            Some(wait) if wait.seeded_enough(status) => {}
            Some(wait) => {
                short.push((id, hash, wait.progress(status), status.total_size));
                continue;
            }
            None => continue,
        }
        if let Some(size) = remove_for_room(pool, deluge, id, &hash, status.total_size).await? {
            freed += size;
            removed += 1;
        }
    }
    if !cuts_seeding || freed >= needed {
        return Ok(removed);
    }
    // Closest to its goal first; the sort is stable, so oldest first among equals.
    short.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (id, hash, _, size) in short {
        if freed >= needed {
            break;
        }
        if let Some(size) = remove_for_room(pool, deluge, id, &hash, size).await? {
            tracing::warn!(download = id, "cut a torrent's seeding short to make room");
            freed += size;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Removes an imported torrent from Deluge with its data to make room; the room it freed, or
/// None when it wasn't removed (Deluge no longer had it, or refused).
async fn remove_for_room(
    pool: &SqlitePool,
    deluge: &deluge::Client,
    id: i64,
    hash: &str,
    size: i64,
) -> anyhow::Result<Option<i64>> {
    match deluge.remove(hash, true).await {
        Ok(true) => {
            if mark(pool, id, "with_data").await? {
                tracing::info!(
                    download = id,
                    "removed an imported torrent with its data to make room"
                );
                return Ok(Some(size.max(0)));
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
    Ok(None)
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
