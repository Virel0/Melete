//! The fuller check of the libraries, which an admin starts: each file is read from start to
//! end, and one that's damaged or cut short is noted in the report of files that don't look
//! right ([`super::odd`]). It reads half the time at most, waits while someone watches, and
//! carries on after a restart with the files it hasn't read. It changes no file.
//!
//! What it sees: a video that ends before it should, or whose parts can't be told from each
//! other somewhere; music that doesn't decode, or not for as long as it says; an EPUB or comic
//! archive with a file inside that isn't what was put in. A video's pictures aren't decoded, which
//! would take many times as long: a few spoilt ones pass.

mod reading;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;

use super::odd::{self, Kind, Stray};
use crate::db::unix_now;
use crate::jobs::pace::Pace;
use reading::Reading;

/// The task's name.
pub const TASK: &str = "full-check";
/// How long after someone's place was last kept they count as watching, in seconds.
const WATCHING: i64 = 90;
/// How often a check that waits looks again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// The files it reads, with what's known of each: books that aren't archives are left out, as
/// are those that couldn't be read when they were new.
macro_rules! files {
    () => {
        "WITH files AS (
             SELECT f.library_id, f.rel_path, f.size, f.modified_at, 'video' AS kind,
                 json_extract(p.info, '$.video[0].codec') AS codec,
                 json_extract(p.info, '$.duration_seconds') AS seconds
             FROM media_files f LEFT JOIN media_probes p ON p.file_id = f.id
             WHERE f.missing_since IS NULL
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 'video', NULL, NULL
             FROM media_extras WHERE missing_since IS NULL
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 'music', NULL,
                 duration_seconds
             FROM music_tracks WHERE missing_since IS NULL
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 'book', NULL, NULL
             FROM book_editions WHERE missing_since IS NULL AND read_error IS NULL
                 AND format IN ('epub', 'cbz', 'cbr', 'cb7')
         ), seen AS (
             SELECT f.*, c.round IS NOT NULL AS read, c.damage
             FROM files f LEFT JOIN file_checks c ON c.library_id = f.library_id
                 AND c.rel_path = f.rel_path AND c.size = f.size
                 AND c.modified_at = f.modified_at
                 AND c.round = (SELECT round FROM full_check)
         ) "
    };
}

/// A file to read.
#[derive(Debug, Clone, sqlx::FromRow)]
struct File {
    library_id: i64,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: i64,
    /// `video`, `music` or `book`.
    kind: String,
    /// A video's codec and how long the file says it is, where that's known.
    codec: Option<String>,
    seconds: Option<f64>,
}

impl File {
    fn path(&self) -> PathBuf {
        Path::new(&self.root).join(&self.rel_path)
    }

    fn name(&self) -> &str {
        self.rel_path.rsplit('/').next().unwrap_or(&self.rel_path)
    }
}

/// Where the check stands.
#[derive(Debug, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Status {
    /// Whether it's on.
    pub running: bool,
    /// Whether it's on and waiting for someone watching.
    #[sqlx(skip)]
    pub waiting: bool,
    /// The files it reads, and their size together.
    pub files: i64,
    pub size: i64,
    /// Those of them it has read.
    pub read: i64,
    pub read_size: i64,
    /// Those of them that are damaged.
    pub damaged: i64,
    pub started_at: Option<i64>,
    /// None while it's on, and when it was stopped before the end.
    pub finished_at: Option<i64>,
}

/// Where the check stands.
pub async fn status(pool: &SqlitePool) -> sqlx::Result<Status> {
    let mut status: Status = sqlx::query_as(concat!(
        files!(),
        "SELECT s.running, s.started_at, s.finished_at, count(f.size) AS files,
             coalesce(sum(f.size), 0) AS size, coalesce(sum(f.read), 0) AS read,
             coalesce(sum(CASE WHEN f.read THEN f.size END), 0) AS read_size,
             count(f.damage) AS damaged
         FROM full_check s LEFT JOIN seen f"
    ))
    .fetch_one(pool)
    .await?;
    status.waiting = status.running && someone_watches(pool).await?;
    Ok(status)
}

/// Turns the check on, for the files it hasn't read, or for all of them again when `everything`.
pub async fn start(pool: &SqlitePool, everything: bool) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE full_check SET running = 1, started_at = ?, finished_at = NULL,
             round = round + ?
         WHERE running = 0",
    )
    .bind(unix_now())
    .bind(everything)
    .execute(pool)
    .await?;
    crate::jobs::FULL_CHECK.notify_one();
    Ok(())
}

/// Turns the check off; what it has read stays read.
pub async fn stop(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("UPDATE full_check SET running = 0")
        .execute(pool)
        .await?;
    Ok(())
}

async fn is_on(pool: &SqlitePool) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT running FROM full_check")
        .fetch_one(pool)
        .await
}

/// Whether someone's place in a video was kept just now.
async fn someone_watches(pool: &SqlitePool) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM playback_progress WHERE updated_at > ?)")
        .bind(unix_now() - WATCHING)
        .fetch_one(pool)
        .await
}

/// Waits until nobody watches anything, converted or not; whether the check is still on.
async fn after_everyone(pool: &SqlitePool) -> sqlx::Result<bool> {
    loop {
        let on = is_on(pool).await?;
        crate::transcode::after_viewers().await;
        if !on || !someone_watches(pool).await? {
            return Ok(on);
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// How a run went.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub read: usize,
    pub damaged: usize,
    /// Files that couldn't be read now: gone or changed since the scan, or refused by the disk.
    pub passed: usize,
    /// Whether it got to the end, rather than being turned off or held up.
    pub finished: bool,
}

/// Reads the files not read yet, while the check is on; None when it's off. Files of a library
/// that stops responding are left for the next run, and the check stays on.
pub async fn run(pool: &SqlitePool, ffmpeg: &Path) -> anyhow::Result<Option<Report>> {
    if !is_on(pool).await? {
        return Ok(None);
    }
    forget_gone(pool).await?;
    let files: Vec<File> = sqlx::query_as(concat!(
        files!(),
        "SELECT f.*, l.path AS root FROM seen f JOIN libraries l ON l.id = f.library_id
         WHERE NOT f.read ORDER BY f.library_id, f.rel_path"
    ))
    .fetch_all(pool)
    .await?;
    let mut report = Report::default();
    let mut down = HashSet::new();
    let pace = Pace::start(TASK, "reading files whole", files.len());
    for file in files {
        if down.contains(&file.library_id) {
            continue;
        }
        if !after_everyone(pool).await? {
            return Ok(Some(report));
        }
        let item = pace.item();
        match reading::read(pool, ffmpeg, &file).await? {
            Reading::Whole(damage) => {
                note(pool, &file, damage.as_deref()).await?;
                report.read += 1;
                if damage.is_some() {
                    report.damaged += 1;
                    odd::check_unreadable(pool).await?;
                }
            }
            Reading::NotNow(why) => {
                tracing::warn!(rel_path = file.rel_path, why, "couldn't read a file whole");
                item.failed();
                report.passed += 1;
            }
            Reading::Down => {
                down.insert(file.library_id);
            }
            Reading::Off => return Ok(Some(report)),
        }
    }
    if down.is_empty() {
        pace.finish();
        report.finished = true;
        sqlx::query("UPDATE full_check SET running = 0, finished_at = ? WHERE running = 1")
            .bind(unix_now())
            .execute(pool)
            .await?;
    }
    Ok(Some(report))
}

async fn note(pool: &SqlitePool, file: &File, damage: Option<&str>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO file_checks (library_id, rel_path, size, modified_at, round, damage)
         VALUES (?, ?, ?, ?, (SELECT round FROM full_check), ?)
         ON CONFLICT (library_id, rel_path) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, round = excluded.round,
             damage = excluded.damage",
    )
    .bind(file.library_id)
    .bind(&file.rel_path)
    .bind(file.size)
    .bind(file.modified_at)
    .bind(damage)
    .execute(pool)
    .await?;
    Ok(())
}

/// A length of time as a player shows it: "1:02:03", "4:05".
fn clock(seconds: f64) -> String {
    let all = seconds as i64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Forgets what was read of files that are gone or changed.
async fn forget_gone(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query(concat!(
        "DELETE FROM file_checks WHERE (library_id, rel_path, size, modified_at) NOT IN (",
        files!(),
        "SELECT library_id, rel_path, size, modified_at FROM files)"
    ))
    .execute(pool)
    .await?;
    Ok(())
}

/// The library's files found damaged and unchanged since, for the report; at most `most`.
pub(super) async fn damaged(
    pool: &SqlitePool,
    library_id: i64,
    most: i64,
) -> sqlx::Result<Vec<Stray>> {
    let found: Vec<(String, String, i64, i64)> = sqlx::query_as(concat!(
        files!(),
        "SELECT c.rel_path, c.damage, c.size, c.modified_at
         FROM file_checks c JOIN files f USING (library_id, rel_path, size, modified_at)
         WHERE c.damage IS NOT NULL AND c.library_id = ? ORDER BY c.rel_path LIMIT ?"
    ))
    .bind(library_id)
    .bind(most)
    .fetch_all(pool)
    .await?;
    Ok(found
        .into_iter()
        .map(|(rel_path, why, size, modified)| Stray {
            rel_path,
            kind: Kind::Damaged,
            why,
            size,
            modified: Some(modified),
            other: None,
        })
        .collect())
}

#[cfg(test)]
mod tests;
