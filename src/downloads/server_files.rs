//! Leftover files in Melete's own folder on the download server: what no torrent in Deluge
//! holds. Each is listed with when it goes, and removed over SFTP once nothing in it has
//! changed for a week and it has been listed for a day. Only what's directly in Melete's own
//! folder is looked at, links are never followed, and without a folder of its own nothing is.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::admin_health::{Finding, Level};

/// How long nothing in a leftover may have changed before it goes.
pub const UNTOUCHED_FOR: i64 = 7 * 86_400;
/// How long a leftover is listed before it goes, so a Deluge that briefly lists less than it
/// has costs nothing.
pub const LISTED_FOR: i64 = 86_400;
/// How often Melete's folder is looked through.
const LOOK_EVERY: Duration = Duration::from_secs(3600);

/// Looks through Melete's folder on the download server every hour for as long as the server
/// runs.
pub async fn tidy_folder_hourly(pool: SqlitePool, pipeline: std::sync::Arc<Pipeline>) {
    loop {
        if let Err(err) = tidy_folder(&pool, &pipeline).await {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't look for leftovers in Melete's folder on the download server"
            );
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Lists what's in Melete's folder on the download server that no torrent holds, and removes
/// what's due; returns how many it removed. Without SFTP or a folder of Melete's own, the list
/// is emptied and nothing is looked at.
pub async fn tidy_folder(pool: &SqlitePool, pipeline: &Pipeline) -> anyhow::Result<usize> {
    let seedbox = pipeline.seedbox.as_ref();
    let own = folder(pool, seedbox).await?;
    let (Some(seedbox), Some(own)) = (seedbox, own) else {
        forget(pool).await?;
        return Ok(0);
    };
    let Some(remote) = seedbox.sftp_path(&own) else {
        forget(pool).await?;
        return Ok(0);
    };
    let Some(held) = holding(pool, &pipeline.deluge, &own).await? else {
        return Ok(0);
    };
    let connection = seedbox.connect().await?;
    if !connection.own_folder(&remote).await? {
        tracing::warn!(
            "Melete's folder on the download server is a link or not a folder; nothing in it is removed"
        );
        forget(pool).await?;
        return Ok(0);
    }
    let now = unix_now();
    let mut found = Vec::new();
    for name in connection.names(&remote).await? {
        if held.contains(&name) || deluge::streaming::reserved(&name) {
            continue;
        }
        let changed = connection.last_changed(&format!("{remote}/{name}")).await?;
        found.push((name, changed.unwrap_or(now).min(now)));
    }
    let due = list(pool, &found, now).await?;
    if due.is_empty() {
        return Ok(0);
    }
    // Asked again just before: a torrent added since the look may hold one now.
    let Some(held) = holding(pool, &pipeline.deluge, &own).await? else {
        return Ok(0);
    };
    let mut removed = 0;
    for name in due.iter().filter(|name| !held.contains(*name)) {
        let path = format!("{remote}/{name}");
        match connection
            .remove_unchanged(&path, now - UNTOUCHED_FOR)
            .await
        {
            Ok(true) => {
                sqlx::query("DELETE FROM download_server_files WHERE name = ?")
                    .bind(name)
                    .execute(pool)
                    .await?;
                tracing::info!(
                    name = name.as_str(),
                    "removed a leftover from Melete's folder on the download server"
                );
                removed += 1;
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(
                name = name.as_str(),
                error = %err,
                "couldn't remove a leftover from Melete's folder on the download server"
            ),
        }
    }
    Ok(removed)
}

/// The names directly in Melete's folder `own` (as Deluge names it) that a torrent in Deluge
/// holds, any torrent, Melete's or not; None when Deluge lists none at all (its daemon lists
/// nothing while it starts), when one is moving its files, or when one holds the folder
/// itself, so nothing in it can be told apart.
///
/// A download Melete still has whose files it may read again holds its names too, whether or
/// not Deluge still has its torrent: one not imported yet (being downloaded, waiting, being
/// copied, or failed and tried again), and one imported whose torrent stays in Deluge or was
/// removed keeping its files (another season of a pack is copied from them later). Only what no
/// download of Melete's has any more, or one removed with its files, is left to go.
async fn holding(
    pool: &SqlitePool,
    deluge: &deluge::Client,
    own: &str,
) -> anyhow::Result<Option<HashSet<String>>> {
    let torrents = deluge.holdings().await?;
    if torrents.is_empty() {
        return Ok(None);
    }
    let recorded = recorded(pool).await?;
    Ok(held(
        own,
        torrents.iter().chain(recorded.iter().map(|(h, t)| (h, t))),
    ))
}

/// The downloads Melete still has whose files it may read again, as Deluge would name what they
/// hold: their hash, save folder, name and files as last recorded.
async fn recorded(pool: &SqlitePool) -> sqlx::Result<Vec<(String, deluge::Holding)>> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT infohash, save_path, name, files FROM downloads
         WHERE source = 'torrent' AND infohash IS NOT NULL AND save_path IS NOT NULL
           AND (deluge_removed IS NULL OR deluge_removed = 'kept_data')",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(hash, save_path, name, files)| {
            let files = files
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default();
            let holding = deluge::Holding {
                save_path,
                name: name.unwrap_or_default(),
                state: "Recorded".into(),
                files,
            };
            (hash, holding)
        })
        .collect())
}

/// What [`holding`] works out from what holds files: each torrent's or download's hash and
/// what it holds.
pub(super) fn held<'a>(
    own: &str,
    torrents: impl IntoIterator<Item = (&'a String, &'a deluge::Holding)>,
) -> Option<HashSet<String>> {
    let inside = format!("{own}/");
    let mut held = HashSet::new();
    for (hash, torrent) in torrents {
        if torrent.state == "Moving" {
            return None;
        }
        let save = torrent.save_path.trim_end_matches('/');
        // Where libtorrent keeps pieces of files not asked for.
        if save == own {
            held.insert(format!(".{hash}.parts"));
        }
        let paths = torrent
            .files
            .iter()
            .map(|file| file.path.as_str())
            .chain([torrent.name.as_str()])
            .filter(|path| !path.is_empty())
            .map(|path| format!("{save}/{}", path.trim_start_matches('/')));
        for path in paths {
            if path == own || own.starts_with(&format!("{path}/")) {
                return None;
            }
            if let Some(rest) = path.strip_prefix(&inside) {
                held.insert(rest.split('/').next().unwrap_or(rest).to_owned());
            }
        }
    }
    Some(held)
}

/// Keeps the list of leftovers found, each listed since it was first found; returns those due
/// to go: unchanged for [`UNTOUCHED_FOR`] and listed for [`LISTED_FOR`].
async fn list(pool: &SqlitePool, found: &[(String, i64)], now: i64) -> anyhow::Result<Vec<String>> {
    let mut tx = crate::db::write(pool).await?;
    let before: HashMap<String, i64> =
        sqlx::query_as("SELECT name, listed_at FROM download_server_files")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    sqlx::query("DELETE FROM download_server_files")
        .execute(&mut *tx)
        .await?;
    let mut due = Vec::new();
    for (name, changed) in found {
        let listed = before.get(name).copied().unwrap_or(now);
        sqlx::query(
            "INSERT INTO download_server_files (name, changed_at, listed_at) VALUES (?, ?, ?)",
        )
        .bind(name)
        .bind(changed)
        .bind(listed)
        .execute(&mut *tx)
        .await?;
        if *changed <= now - UNTOUCHED_FOR && listed <= now - LISTED_FOR {
            due.push(name.clone());
        }
    }
    tx.commit().await?;
    Ok(due)
}

/// Empties the list: there's no folder of Melete's own to look in.
async fn forget(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM download_server_files")
        .execute(pool)
        .await?;
    Ok(())
}

/// What admin health says about leftovers in Melete's folder, if there are any: the first few
/// by when they go.
pub async fn server_files_finding(pool: &SqlitePool) -> sqlx::Result<Option<Finding>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, date(max(changed_at + ?1, listed_at + ?2), 'unixepoch') AS goes
         FROM download_server_files ORDER BY goes, name",
    )
    .bind(UNTOUCHED_FOR)
    .bind(LISTED_FOR)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut named: Vec<String> = rows
        .iter()
        .take(3)
        .map(|(name, goes)| format!("{name} (goes on {goes})"))
        .collect();
    if rows.len() > 3 {
        named.push(format!("{} more", rows.len() - 3));
    }
    let count = rows.len();
    Ok(Some(Finding {
        level: Level::Note,
        code: "download_server_files",
        message: format!(
            "In Melete's folder on the download server, {} no torrent in Deluge holds: {}. Each goes once nothing in it has changed for 7 days and it has been listed for a day; one that changes stays longer.",
            if count == 1 {
                "1 file or folder".to_owned()
            } else {
                format!("{count} files or folders")
            },
            named.join(", ")
        ),
        count: count as i64,
        id: None,
    }))
}

#[cfg(test)]
mod tests;
