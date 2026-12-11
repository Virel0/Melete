//! The disks the automatic mode looks at: libraries grouped by the file system they're on, and
//! the space already on its way back on each.

use super::*;

/// Free space within which two file systems of the same size count as one: subvolumes of one
/// pool (btrfs, ZFS) have devices of their own but share the pool's room, and what's free moves
/// a little between two measurements.
const SAME_POOL: u64 = 1 << 30;

/// A disk holding libraries, as measured.
pub(super) struct Disk {
    pub(super) space: Space,
    /// Its devices.
    devices: Vec<u64>,
    /// Its libraries, by id and name.
    pub(super) libraries: Vec<(i64, String)>,
}

impl Disk {
    /// Whether the library is on this disk.
    pub(super) fn holds(&self, library: i64) -> bool {
        self.libraries.iter().any(|(id, _)| *id == library)
    }

    /// The library's name.
    pub(super) fn name_of(&self, library: i64) -> String {
        self.libraries
            .iter()
            .find(|(id, _)| *id == library)
            .map(|(_, name)| name.clone())
            .unwrap_or_default()
    }

    /// Whether a file system measured as `device` and `space` is this disk: the same device, or
    /// one of the same size with as much free, give or take [`SAME_POOL`].
    fn is(&self, device: u64, space: Space) -> bool {
        self.devices.contains(&device)
            || (self.space.total == space.total && self.space.free.abs_diff(space.free) < SAME_POOL)
    }
}

/// The disks holding movies and series libraries; a library that can't be measured in time, or
/// isn't responding, is left out.
pub(super) async fn disks(pool: &SqlitePool, measure: Measure) -> sqlx::Result<Vec<Disk>> {
    let libraries: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, name, path FROM libraries WHERE kind IN ('movies', 'shows') ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let mut disks: Vec<Disk> = Vec::new();
    for (id, name, path) in libraries {
        let at = std::path::PathBuf::from(&path);
        let folder = at.clone();
        let measured =
            crate::library::health::within(&at, crate::library::health::LIMIT, move || {
                measure(&folder)
            })
            .await;
        match measured {
            Ok(Ok((device, space))) => match disks.iter_mut().find(|d| d.is(device, space)) {
                Some(disk) => {
                    disk.devices.push(device);
                    disk.space.free = disk.space.free.min(space.free);
                    disk.libraries.push((id, name));
                }
                None => disks.push(Disk {
                    space,
                    devices: vec![device],
                    libraries: vec![(id, name)],
                }),
            },
            Ok(Err(err)) => {
                tracing::warn!(library = name, error = %err, "make room couldn't measure free space; left alone");
            }
            Err(down) => {
                tracing::warn!(
                    library = name,
                    why = down.why,
                    "make room left a library that isn't responding alone"
                );
            }
        }
    }
    Ok(disks)
}

/// Space on its way back for `libraries`: what's in their trash, freed when it's emptied, and
/// what the automatic mode's swaps and compressions still under way are expected to free.
pub(super) async fn coming_free(
    pool: &SqlitePool,
    libraries: &[(i64, String)],
) -> sqlx::Result<i64> {
    let ids = serde_json::to_string(&libraries.iter().map(|(id, _)| id).collect::<Vec<_>>())
        .expect("a list of numbers serialises");
    sqlx::query_scalar(
        "WITH chosen AS (SELECT value AS id FROM json_each(?1))
         SELECT coalesce((SELECT sum(size) FROM trashed_files WHERE deleted_at IS NULL
                 AND restored_at IS NULL AND library_id IN (SELECT id FROM chosen)), 0)
              + coalesce((SELECT sum(a.saves) FROM make_room_auto_actions a
                 WHERE a.library_id IN (SELECT id FROM chosen) AND a.undone_at IS NULL
                   AND a.action IN ('swap', 'compress')
                   AND (EXISTS (SELECT 1 FROM swaps s JOIN media_files f ON f.id = s.file_id
                           WHERE s.state IN ('waiting', 'grabbed')
                             AND a.title_id = CASE a.kind WHEN 'movie' THEN f.movie_id
                                 ELSE f.series_id END)
                     OR EXISTS (SELECT 1 FROM compressions c JOIN media_files f ON f.id = c.file_id
                           WHERE c.state IN ('waiting', 'running')
                             AND a.title_id = CASE a.kind WHEN 'movie' THEN f.movie_id
                                 ELSE f.series_id END))), 0)",
    )
    .bind(ids)
    .fetch_one(pool)
    .await
}

/// Titles acted on since `since`, undone ones included.
pub(super) async fn acted_since(pool: &SqlitePool, since: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM make_room_auto_actions WHERE acted_at >= ?")
        .bind(since)
        .fetch_one(pool)
        .await
}
