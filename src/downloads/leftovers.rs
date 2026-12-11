//! Torrents left in Deluge that Melete doesn't follow: ones carrying its label that it no
//! longer follows, and others in error. Both are listed for an admin; those with the label are
//! removed with their data once seeded ([`clear_leftovers`]), the others never.

use std::collections::{HashMap, HashSet};

use sqlx::SqlitePool;

use crate::admin_health::{Finding, Level};
use crate::db::unix_now;
use crate::deluge;

/// How long a torrent with Melete's label may go without a download of Melete's: a grab
/// records its download just after Deluge takes the torrent.
const GRACE_SECS: f64 = 3600.0;

mod going;

pub use going::*;

/// Asks Deluge for the torrents with Melete's label and those in error, and keeps the list of
/// those Melete doesn't follow; returns how many there are. Melete's label is asked about only
/// once it's set up. Anything odd in Deluge's answers leaves the last list as it was.
pub async fn find_leftovers(pool: &SqlitePool, deluge: &deluge::Client) -> anyhow::Result<usize> {
    let labelled = if deluge.label_set_up().await.is_some() {
        deluge.labelled().await?
    } else {
        Default::default()
    };
    let errored = deluge.errored().await?;
    let followed: HashSet<String> = sqlx::query_scalar(
        "SELECT infohash FROM downloads WHERE infohash IS NOT NULL AND deluge_removed IS NULL",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let now = unix_now() as f64;
    let mut found: Vec<(String, &str)> = Vec::new();
    for (hash, status) in labelled {
        let hash = hash.to_ascii_lowercase();
        let settled = status.time_added.is_some_and(|at| now - at >= GRACE_SECS);
        if settled && !followed.contains(&hash) {
            found.push((hash, "labelled"));
        }
    }
    for hash in errored.into_keys() {
        let hash = hash.to_ascii_lowercase();
        if !followed.contains(&hash) && !found.iter().any(|(h, _)| *h == hash) {
            found.push((hash, "errored"));
        }
    }
    let mut tx = crate::db::write(pool).await?;
    // When each was first found, by Melete's own clock, kept from one look to the next.
    let listed: HashMap<String, i64> = sqlx::query_as(
        "SELECT infohash, listed_at FROM download_leftovers WHERE listed_at IS NOT NULL",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    sqlx::query("DELETE FROM download_leftovers")
        .execute(&mut *tx)
        .await?;
    for (hash, kind) in &found {
        sqlx::query("INSERT INTO download_leftovers (infohash, kind, listed_at) VALUES (?, ?, ?)")
            .bind(hash)
            .bind(kind)
            .bind(listed.get(hash).copied().unwrap_or(now as i64))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(found.len())
}

/// What an admin should know about torrents left in Deluge, if there are any.
pub async fn leftovers_finding(pool: &SqlitePool) -> sqlx::Result<Option<Finding>> {
    let (labelled, errored): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE kind = 'labelled'), count(*) FILTER (WHERE kind = 'errored')
         FROM download_leftovers",
    )
    .fetch_one(pool)
    .await?;
    let mut parts = Vec::new();
    if labelled > 0 {
        parts.push(format!(
            "{labelled} {} Melete's label that it no longer follows: {} goes, with its data, once it has seeded as its indexer asks, or as a private tracker might when Melete doesn't know which.",
            if labelled == 1 {
                "torrent carries"
            } else {
                "torrents carry"
            },
            if labelled == 1 { "it" } else { "each" }
        ));
    }
    if errored > 0 {
        parts.push(format!(
            "{errored} {}{}",
            if labelled > 0 { "other " } else { "" },
            if errored == 1 {
                "torrent is in error: Melete leaves it be; remove it in Deluge if it isn't needed."
            } else {
                "torrents are in error: Melete leaves them be; remove them in Deluge if they aren't needed."
            }
        ));
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Ok(Some(Finding {
        level: Level::Waiting,
        code: "download_server_leftovers",
        message: format!("In Deluge, {}", parts.join(" ")),
        count: labelled + errored,
        id: None,
    }))
}

#[cfg(test)]
mod tests;
