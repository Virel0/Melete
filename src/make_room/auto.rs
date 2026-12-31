//! Make room's automatic mode: off until an admin turns it on (`MELETE_MAKE_ROOM_AUTO`) and sets
//! how much to keep free (`MELETE_MAKE_ROOM_AUTO_FREE_GB`). Every [`EVERY`], each disk holding a
//! movies or series library is measured; on one with less free than that, it acts on that disk's
//! suggestions, the strongest first, until what it expects to free covers the shortfall:
//! compressing a title when it can, else swapping it for a smaller release (while downloads are
//! on), else, only when deleting is what's suggested, moving it to its library's trash. It uses
//! the same code the admin's own actions on the Make room page do, so a deleted title's files
//! wait 30 days in the trash and nothing is ever deleted here. It acts on movies, shows and
//! anime alike unless it's kept to some of them (`MELETE_MAKE_ROOM_AUTO_AREAS`).
//!
//! Its limits: at most `MELETE_MAKE_ROOM_AUTO_DAILY` titles in any 24 hours; a disk it can't
//! measure (or whose library isn't responding) is left alone; space already on its way back
//! counts as free (what's in that disk's libraries' trash, freed when it's emptied, and what its
//! own swaps and compressions under way are expected to free), so it never acts twice for the
//! same shortfall. A title it acted on in the last 30 days, undone or not, isn't acted on again,
//! nor is a swap or compression tried again that failed or found nothing for that title. Each
//! run that acts sends an alert listing what it did, even when it stops on an error; each action
//! can be undone from the Make room page ([`undo`]).

use std::path::Path;
use std::time::Duration;

use sqlx::SqlitePool;

use super::{Action, Choice, Suggestion};
use crate::db::unix_now;
use crate::disk::Space;

mod acting;
mod areas;
mod disks;
mod undo;
use acting::*;
pub use areas::{Areas, CHOICES};
use disks::*;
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
    /// The areas whose titles it acts on.
    pub areas: Areas,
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
    let areas = crate::settings::value(pool, areas::AREAS_SETTING).await?;
    let areas = Areas::of(areas.as_deref());
    Ok(free.map(|free| Limits { free, daily, areas }))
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
    /// Its files were still moving to the trash when it was logged: they're recorded there once
    /// the move finishes, and put back from Replaced files rather than undone here.
    pub moving: bool,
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
/// nothing while the mode is off. What was done is alerted even when it stops on an error.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn tick(pool: &SqlitePool, measure: Measure) -> anyhow::Result<Vec<Done>> {
    let mut done = Vec::new();
    let ran = act_where_short(pool, measure, &mut done).await;
    if !done.is_empty() {
        let said = alert(&done);
        #[cfg(test)]
        SENT.with(|sent| sent.borrow_mut().push(said.clone()));
        crate::alerts::send(pool, &said).await;
    }
    ran.map(|()| done)
}

#[cfg(test)]
thread_local! {
    /// The alerts this thread's ticks sent, for tests.
    static SENT: std::cell::RefCell<Vec<crate::alerts::Alert>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Acts on each short disk's suggestions, adding what it did to `done` as it goes.
async fn act_where_short(
    pool: &SqlitePool,
    measure: Measure,
    done: &mut Vec<Done>,
) -> anyhow::Result<()> {
    let Some(set) = limits(pool).await? else {
        return Ok(());
    };
    let mut left = set.daily - acted_since(pool, unix_now() - DAY).await?;
    let disks = disks(pool, measure).await?;
    if left <= 0 || disks.iter().all(|d| d.space.free >= set.free) {
        return Ok(());
    }
    let major = super::major_studios(pool).await?;
    let suggested = super::suggestions(pool, &major).await?;
    let downloads = crate::settings::value(pool, "MELETE_DOWNLOADS")
        .await?
        .as_deref()
        == Some("on");
    for disk in &disks {
        let coming = coming_free(pool, &disk.libraries).await?;
        let mut needed = i128::from(set.free) - i128::from(disk.space.free) - i128::from(coming);
        let here = |s: &&Suggestion| disk.holds(s.library_id) && set.areas.hold(s);
        for s in suggested.iter().filter(here) {
            if needed <= 0 || left <= 0 {
                break;
            }
            if acted_lately(pool, s).await? {
                continue;
            }
            let Some(choice) = choose(s, downloads, tried(pool, s).await?) else {
                continue;
            };
            // Turned off, or kept to other areas, meanwhile: nothing more.
            if limits(pool).await?.is_none_or(|now| now.areas != set.areas) {
                return Ok(());
            }
            match act(pool, s, choice, disk.name_of(s.library_id), done).await? {
                Outcome::Done(saves) => {
                    needed -= i128::from(saves);
                    left -= 1;
                }
                // Its library's share is slow: nothing more until the next look.
                Outcome::Moving => return Ok(()),
                Outcome::Skipped => {}
            }
        }
    }
    Ok(())
}

/// Swaps or compressions of a title that already failed or found nothing, so aren't tried again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Tried {
    pub compress_failed: bool,
    pub swap_failed: bool,
}

/// What to do with a suggested title: compress it when it can be; else swap it while downloads
/// are on; else move it to the trash, only when that's what's suggested. A swap or compression
/// that already failed or found nothing for it isn't chosen again. None when nothing fits.
pub(crate) fn choose(s: &Suggestion, downloads: bool, tried: Tried) -> Option<Choice> {
    let of = |action| s.options.iter().find(|c| c.action == action).copied();
    of(Action::Compress)
        .filter(|_| !tried.compress_failed)
        .or_else(|| of(Action::Swap).filter(|_| downloads && !tried.swap_failed))
        .or_else(|| of(Action::Delete).filter(|_| s.action == Action::Delete))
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
                Action::Delete if d.moving => {
                    "being moved to the trash (slowly: once there, put it back from Replaced files if needed)"
                }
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
