//! Imported torrents from an indexer whose seeding is set: a public tracker's are removed from
//! Deluge at once, a private tracker's once they've seeded to its ratio or hours. Their data
//! goes too only when the general setting for imported torrents says with its data.

use super::*;

/// What a torrent from an indexer set as `tracker` waits for before it goes; None for one that
/// never goes (a private tracker with neither a ratio nor hours, which setting it refuses).
pub(in crate::downloads) fn indexer_wait(
    tracker: &str,
    ratio: Option<f64>,
    hours: Option<f64>,
    with_data: bool,
) -> Option<Clearing> {
    match tracker {
        "public" => Some(Clearing {
            with_data,
            ratio: None,
            seed_for: None,
        }),
        "private" if ratio.is_some() || hours.is_some() => Some(Clearing {
            with_data,
            ratio,
            seed_for: hours.map(|hours| (hours * 3600.0) as i64),
        }),
        _ => None,
    }
}

/// An imported torrent from an indexer whose seeding is set: its download, hash, and the
/// indexer's tracker, ratio and hours.
type Seeded = (i64, String, String, Option<f64>, Option<f64>);

/// Removes imported torrents Melete added from indexers whose seeding is set, each once it has
/// seeded as its indexer says; returns how many it removed. Whatever the general setting for
/// imported torrents says about when, this is when for them.
pub async fn clear_by_indexer(pool: &SqlitePool, deluge: &deluge::Client) -> anyhow::Result<usize> {
    let with_data = crate::settings::value(pool, REMOVE_SETTING)
        .await?
        .as_deref()
        == Some("with_data");
    let rows: Vec<Seeded> = sqlx::query_as(
        "SELECT d.id, d.infohash, i.tracker, i.seed_ratio, i.seed_hours
         FROM downloads d JOIN indexers i ON i.id = d.indexer_id
         WHERE d.source = 'torrent' AND d.state = 'imported' AND d.added_here = 1
           AND d.deluge_removed IS NULL AND d.infohash IS NOT NULL AND i.tracker IS NOT NULL
         ORDER BY d.id",
    )
    .fetch_all(pool)
    .await?;
    let rows = rows
        .into_iter()
        .filter_map(|(id, hash, tracker, ratio, hours)| {
            indexer_wait(&tracker, ratio, hours, with_data).map(|clearing| (id, hash, clearing))
        })
        .collect();
    clear_rows(pool, deluge, rows).await
}

#[cfg(test)]
mod tests;
