//! Make room's automatic mode: off until an admin turns it on (`MELETE_MAKE_ROOM_AUTO`) and sets
//! how much to keep free (`MELETE_MAKE_ROOM_AUTO_FREE_GB`). Every [`EVERY`], each disk holding a
//! movies or series library is measured; on one with less free than that, it acts on that disk's
//! suggestions, the strongest first, until what it expects to free covers the shortfall:
//! compressing a title when it can, else swapping it for a smaller release (while downloads are
//! on), else, only when deleting is what's suggested, moving it to its library's trash. It uses
//! the same code the admin's own actions on the Make room page do, so a deleted title's files
//! wait 30 days in the trash and nothing is ever deleted here.
//!
//! Its limits: at most `MELETE_MAKE_ROOM_AUTO_DAILY` titles in any 24 hours; a disk it can't
//! measure (or whose library isn't responding) is left alone; space already on its way back
//! counts as free (what's in that disk's libraries' trash, freed when it's emptied, and what its
//! own swaps and compressions under way are expected to free), so it never acts twice for the
//! same shortfall. Each run that acts sends an alert listing what it did; each action can be
//! undone from the Make room page ([`undo`]).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use sqlx::SqlitePool;

use super::{Action, Choice, Suggestion};
use crate::db::unix_now;
use crate::disk::Space;

mod undo;
pub use undo::*;

/// Whether the automatic mode is on: `on` turns it on; anything else is off.
pub const SETTING: &str = "MELETE_MAKE_ROOM_AUTO";
/// The gigabytes to keep free on each library's disk; without a positive number it does nothing.
pub const FREE_SETTING: &str = "MELETE_MAKE_ROOM_AUTO_FREE_GB";
/// The most titles it acts on in any 24 hours.
pub const DAILY_SETTING: &str = "MELETE_MAKE_ROOM_AUTO_DAILY";
/// Titles a day when [`DAILY_SETTING`] isn't set.
pub const DAILY: i64 = 3;
/// The most [`DAILY_SETTING`] may allow.
pub const MOST_DAILY: i64 = 20;
/// How often free space is looked at.
pub const EVERY: Duration = Duration::from_secs(3600);
const DAY: i64 = 86_400;

/// The automatic mode's limits, as set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes to keep free on each library's disk.
    pub free: u64,
    /// The most titles in any 24 hours.
    pub daily: i64,
}

/// The limits it acts within; None while it's off, or on without a level to keep free.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn limits(pool: &SqlitePool) -> sqlx::Result<Option<Limits>> {
    if crate::settings::value(pool, SETTING).await?.as_deref() != Some("on") {
        return Ok(None);
    }
    let set = |v: Option<String>| v.and_then(|v| v.trim().parse::<f64>().ok());
    let free = set(crate::settings::value(pool, FREE_SETTING).await?)
        .filter(|gb| gb.is_finite() && *gb > 0.0)
        .map(|gb| (gb * 1e9) as u64);
    let daily = set(crate::settings::value(pool, DAILY_SETTING).await?)
        .filter(|n| n.is_finite())
        .map_or(DAILY, |n| (n as i64).clamp(0, MOST_DAILY));
    Ok(free.map(|free| Limits { free, daily }))
}

/// What a disk is measured as: the device it's on, which libraries share, and its room.
pub type Measure = fn(&Path) -> std::io::Result<(u64, Space)>;

/// The device a library's folder is on, and that file system's room.
pub fn measure(path: &Path) -> std::io::Result<(u64, Space)> {
    use std::os::unix::fs::MetadataExt;
    let device = std::fs::metadata(path)?.dev();
    Ok((device, crate::disk::space(path)?))
}

/// One title the automatic mode acted on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// Its entry in the log, for undoing it.
    pub id: i64,
    /// The library's name.
    pub library: String,
    /// The title and its year, as listed.
    pub title: String,
    pub action: Action,
    /// The space it's expected to free, in bytes.
    pub saves: i64,
}

/// Looks at free space for as long as the server runs, acting where it's short.
pub async fn run(pool: SqlitePool) {
    loop {
        tokio::time::sleep(EVERY).await;
        match tick(&pool, measure).await {
            Ok(done) if !done.is_empty() => {
                tracing::info!(titles = done.len(), "make room acted on its own");
            }
            Ok(_) => {}
            Err(err) => tracing::warn!(error = format!("{err:#}"), "make room's automatic mode"),
        }
    }
}

/// One look at free space, acting where it's short, within the limits; what it did. Does
/// nothing while the mode is off.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn tick(pool: &SqlitePool, measure: Measure) -> anyhow::Result<Vec<Done>> {
    let Some(set) = limits(pool).await? else {
        return Ok(Vec::new());
    };
    let mut left = set.daily - acted_since(pool, unix_now() - DAY).await?;
    if left <= 0 {
        return Ok(Vec::new());
    }
    let disks = disks(pool, measure).await?;
    if disks.values().all(|d| d.space.free >= set.free) {
        return Ok(Vec::new());
    }
    let major = super::major_studios(pool).await?;
    let suggested = super::suggestions(pool, &major).await?;
    let downloads = crate::settings::value(pool, "MELETE_DOWNLOADS")
        .await?
        .as_deref()
        == Some("on");
    let mut done = Vec::new();
    for disk in disks.values() {
        let coming = coming_free(pool, &disk.libraries).await?;
        let mut needed = i128::from(set.free) - i128::from(disk.space.free) - coming as i128;
        for s in suggested
            .iter()
            .filter(|s| disk.libraries.iter().any(|(id, _)| *id == s.library_id))
        {
            if needed <= 0 || left <= 0 {
                break;
            }
            let Some(choice) = choose(s, downloads) else {
                continue;
            };
            // Turned off meanwhile: nothing more.
            if limits(pool).await?.is_none() {
                return finish(pool, done).await;
            }
            let library = disk
                .libraries
                .iter()
                .find(|(id, _)| *id == s.library_id)
                .map(|(_, name)| name.clone())
                .unwrap_or_default();
            if let Some(acted) = act(pool, s, choice, library).await? {
                needed -= i128::from(acted.saves);
                left -= 1;
                done.push(acted);
            }
        }
    }
    finish(pool, done).await
}

/// Sends the alert for what a run did, if anything; what it did.
async fn finish(pool: &SqlitePool, done: Vec<Done>) -> anyhow::Result<Vec<Done>> {
    if !done.is_empty() {
        crate::alerts::send(pool, &alert(&done)).await;
    }
    Ok(done)
}

/// A disk holding libraries, as measured.
struct Disk {
    space: Space,
    /// Its libraries, by id and name.
    libraries: Vec<(i64, String)>,
}

/// The disks holding movies and series libraries, by device; a library that can't be measured
/// in time, or isn't responding, is left out.
async fn disks(pool: &SqlitePool, measure: Measure) -> sqlx::Result<BTreeMap<u64, Disk>> {
    let libraries: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, name, path FROM libraries WHERE kind IN ('movies', 'shows') ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let mut disks: BTreeMap<u64, Disk> = BTreeMap::new();
    for (id, name, path) in libraries {
        let at = std::path::PathBuf::from(&path);
        let folder = at.clone();
        let measured =
            crate::library::health::within(&at, crate::library::health::LIMIT, move || {
                measure(&folder)
            })
            .await;
        match measured {
            Ok(Ok((device, space))) => {
                disks
                    .entry(device)
                    .or_insert(Disk {
                        space,
                        libraries: Vec::new(),
                    })
                    .libraries
                    .push((id, name));
            }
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
async fn coming_free(pool: &SqlitePool, libraries: &[(i64, String)]) -> sqlx::Result<i64> {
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
async fn acted_since(pool: &SqlitePool, since: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM make_room_auto_actions WHERE acted_at >= ?")
        .bind(since)
        .fetch_one(pool)
        .await
}

/// What to do with a suggested title: compress it when it can be; else swap it while downloads
/// are on; else move it to the trash, only when that's what's suggested. None when nothing
/// fits.
pub(crate) fn choose(s: &Suggestion, downloads: bool) -> Option<Choice> {
    let of = |action| s.options.iter().find(|c| c.action == action).copied();
    of(Action::Compress)
        .or_else(|| of(Action::Swap).filter(|_| downloads))
        .or_else(|| of(Action::Delete).filter(|_| s.action == Action::Delete))
}

/// Acts on one title as an admin's action on the Make room page would, and logs it; None when
/// it couldn't be done (it's left for an admin, and said in the server's log).
async fn act(
    pool: &SqlitePool,
    s: &Suggestion,
    choice: Choice,
    library: String,
) -> anyhow::Result<Option<Done>> {
    let series = s.kind == "series";
    let (saves, trashed) = match choice.action {
        Action::Compress => match super::compressing::start(pool, series, s.id).await? {
            Ok(_) => (choice.saves, Vec::new()),
            Err(why) => return skipped(s, format!("{why:?}")),
        },
        Action::Swap => match super::swapping::start(pool, series, s.id).await? {
            Ok(_) => (choice.saves, Vec::new()),
            Err(why) => return skipped(s, format!("{why:?}")),
        },
        Action::Delete => match crate::upgrades::remove_title(pool, series, s.id).await? {
            Ok(removed) => (removed.size, removed.trashed),
            Err(why) => return skipped(s, format!("{why:?}")),
        },
    };
    let title = match s.year {
        Some(year) => format!("{} ({year})", s.title),
        None => s.title.clone(),
    };
    let id = log(pool, s, choice.action, saves, &title, &trashed).await?;
    Ok(Some(Done {
        id,
        library,
        title,
        action: choice.action,
        saves,
    }))
}

fn skipped(s: &Suggestion, why: String) -> anyhow::Result<Option<Done>> {
    tracing::info!(
        kind = s.kind,
        id = s.id,
        why,
        "make room's automatic mode left a title alone"
    );
    Ok(None)
}

/// Logs one action, with the trash entries a delete made; its id.
async fn log(
    pool: &SqlitePool,
    s: &Suggestion,
    action: Action,
    saves: i64,
    title: &str,
    trashed: &[i64],
) -> sqlx::Result<i64> {
    let mut tx = crate::db::write(pool).await?;
    let id = sqlx::query(
        "INSERT INTO make_room_auto_actions (library_id, kind, title_id, title, action, saves,
             acted_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(s.library_id)
    .bind(s.kind)
    .bind(s.id)
    .bind(title)
    .bind(action_name(action))
    .bind(saves.max(0))
    .bind(unix_now())
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    for entry in trashed {
        sqlx::query("INSERT INTO make_room_auto_trash (action_id, trashed_file_id) VALUES (?, ?)")
            .bind(id)
            .bind(entry)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// An action as it's stored and served.
pub(crate) fn action_name(action: Action) -> &'static str {
    match action {
        Action::Delete => "delete",
        Action::Swap => "swap",
        Action::Compress => "compress",
    }
}

/// The alert for what a run did: each title, what was done and in which library, and how to
/// undo it.
pub(crate) fn alert(done: &[Done]) -> crate::alerts::Alert {
    let lines: Vec<String> = done
        .iter()
        .map(|d| {
            let what = match d.action {
                Action::Delete => "moved to the trash",
                Action::Swap => "to be swapped for a smaller release",
                Action::Compress => "to be compressed",
            };
            format!(
                "{} ({}): {what}, about {:.1} GB",
                d.title,
                d.library,
                d.saves as f64 / 1e9
            )
        })
        .collect();
    crate::alerts::Alert {
        title: format!(
            "Make room acted on {} {} to free space",
            done.len(),
            if done.len() == 1 { "title" } else { "titles" }
        ),
        message: format!(
            "Free space fell below the level set, so Make room's automatic mode acted:\n{}\n\nFiles moved to the trash stay there 30 days, and the space comes free when they're deleted or the trash is emptied. Undo any of it from Make room's automatic mode in the web UI.",
            lines.join("\n")
        ),
    }
}

#[cfg(test)]
mod tests;
