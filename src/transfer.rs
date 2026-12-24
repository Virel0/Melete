//! Bringing finished downloads home: over SFTP from the seedbox straight into the library
//! folder they belong in, each file under a hidden temporary name (which
//! scans skip) and then put in place. A transfer cut off resumes where it stopped.
//!
//! Nothing in the library is overwritten, moved or deleted: a file of the same
//! name already there stops the import, and new files are put in place with a hard link, which
//! fails rather than replace one. Only regular files inside Deluge's folder for finished
//! torrents are fetched; links on the seedbox are refused.
//!
//! An album goes in "Album (Year)" in its artist's folder in the music library:
//! its tracks, keeping their disc folders, and its cover image. Its tracks are then fixed
//! ([`album_fix`]) before the download counts as imported.

use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::album_fix::{self, Fixes};
use crate::db::unix_now;
use crate::deluge::TorrentFile;
use crate::downloads::Pipeline;
use crate::library::{AUDIO_EXTENSIONS, COVER_NAMES, IMAGE_EXTENSIONS};
use crate::search::Target;
use crate::seedbox::{Connection, Seedbox};

/// A download's message while its copied files are checked against its title, before any is
/// placed: copy progress isn't shown then, since the copy is done.
pub const CHECKING: &str = "checking it's the right title by its running time";

mod again;
mod books;
mod cleanup;
mod comics;
mod copies;
mod copy;
mod destination;
mod extras;
mod identity;
mod needs;
mod parts;
mod picking;
mod place;
mod seasons;
mod tracking;
mod verify;

pub use again::*;
pub(crate) use books::{
    BookStop, WantedBook, destination as book_destination, hold, misfit, pick, wanted_book,
};
pub(crate) use cleanup::{clean_up, make_dirs};
pub(crate) use comics::{
    WantedComic, decided_volumes, destination as comic_destination, misfit as comic_misfit,
    volumes as comic_volumes, wanted_comic,
};
pub use copy::*;
pub(crate) use destination::*;
pub(crate) use extras::*;
pub(crate) use identity::*;
pub(crate) use picking::*;
pub(crate) use place::*;
pub use seasons::reopen_packs;
use tracking::*;

/// How often to look for finished downloads when there's nothing to do.
const IDLE: Duration = Duration::from_secs(60);
/// The longest wait between attempts.
const MAX_BACKOFF: i64 = 6 * 3600;
/// Tries before a download that keeps failing is given up on (about two and a half days).
const MAX_ATTEMPTS: i64 = 12;

/// What's fetched: videos and subtitles. Samples, screenshots and info files stay behind, as
/// a cron-based sync script would leave them.
const VIDEO: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "mov", "wmv", "webm", "mpg", "mpeg",
];
const SUBTITLES: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "vtt", "sup"];

/// Why a transfer stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// Worth trying again later (the network, the seedbox, a read-only library).
    Retry(String),
    /// Its library isn't responding: tried again in a minute, without counting as a try, and
    /// saying why in the meantime.
    Wait(String),
    /// Won't fix itself; the download is marked failed.
    Fail(String),
    /// It doesn't run as long as the title it's for, or how long it runs can't be read: it's
    /// held back (nothing placed, its part files gone), marked failed and blocklisted.
    NotTheTitle(String),
    /// The title, but nothing in it the profile's viewers understand: neither audio nor
    /// subtitles in the language it needs (`needs`). Held back, failed and blocklisted as
    /// [`Stop::NotTheTitle`] is, and searched for again, without counting against its runtime.
    Unsuitable(String),
    /// Not the title, but an earlier try already put some of its files in the library: nothing
    /// more is placed, those stay, and it's marked failed and blocklisted for an admin to check,
    /// without searching again.
    Held(String),
}

impl From<std::io::Error> for Stop {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::ReadOnlyFilesystem | ErrorKind::PermissionDenied => Stop::Retry(format!(
                "the library folder isn't writable ({err}); the libraries are mounted read-only until automation is turned on (drop \":ro\" from their mounts in compose.yaml)"
            )),
            _ => Stop::Retry(format!("writing to the library: {err}")),
        }
    }
}

/// [`work_with`] without TMDB.
#[cfg(test)]
pub async fn work(pool: SqlitePool, pipeline: Arc<Pipeline>, fixes: Arc<Fixes>) {
    work_with(pool, pipeline, fixes, None).await;
}

/// Copies finished downloads home for as long as the server runs, searching again (with TMDB
/// when it's set up) for a title whose download proved not to be it.
pub async fn work_with(
    pool: SqlitePool,
    pipeline: Arc<Pipeline>,
    fixes: Arc<Fixes>,
    tmdb: Option<Arc<crate::tmdb::Client>>,
) {
    let Some(seedbox) = pipeline.seedbox.as_ref() else {
        return;
    };
    let sources = crate::fulfil::Sources {
        tmdb,
        slskd: None,
        pipeline: Some(pipeline.clone()),
        musicbrainz: None,
    };
    // A transfer cut off by a restart starts again, resuming its files.
    if let Err(err) =
        sqlx::query(
            "UPDATE downloads SET state = 'completed' WHERE state = 'transferring' AND source = 'torrent'",
        )
            .execute(&pool)
            .await
    {
        tracing::warn!(error = %err, "couldn't reset interrupted transfers");
    }
    let mut reopened_at: Option<std::time::Instant> = None;
    loop {
        // Packs brought home for one season, opened again for their others: at the start, then
        // hourly, for any imported meanwhile.
        if reopened_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600)) {
            reopened_at = Some(std::time::Instant::now());
            if let Err(err) = reopen_packs(&pool).await {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "couldn't open packs again for their other seasons"
                );
            }
        }
        match next_due(&pool).await {
            Ok(Some(id)) => {
                if let Err(err) = bring_home(&pool, seedbox, Some(&fixes), &sources, id).await {
                    // Don't leave it "transferring" until the next restart.
                    let _ = sqlx::query(
                        "UPDATE downloads SET state = 'completed', next_attempt_at = ? WHERE id = ? AND state = 'transferring'",
                    )
                    .bind(unix_now() + IDLE.as_secs() as i64)
                    .bind(id)
                    .execute(&pool)
                    .await;
                    tracing::warn!(
                        download = id,
                        error = format!("{err:#}"),
                        "transfer bookkeeping failed"
                    );
                    tokio::time::sleep(IDLE).await;
                }
            }
            Ok(None) => tokio::time::sleep(IDLE).await,
            Err(err) => {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "couldn't look for finished downloads"
                );
                tokio::time::sleep(IDLE).await;
            }
        }
    }
}

async fn next_due(pool: &SqlitePool) -> anyhow::Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        // A Soulseek download is brought home from slskd's folder, not the seedbox; a held one
        // waits on the download server for an admin.
        "SELECT id FROM downloads
         WHERE state = 'completed' AND (next_attempt_at IS NULL OR next_attempt_at <= ?)
           AND source = 'torrent' AND held IS NULL
         ORDER BY completed_at, id LIMIT 1",
    )
    .bind(unix_now())
    .fetch_optional(pool)
    .await?)
}

#[derive(sqlx::FromRow)]
struct Row {
    title: String,
    wanted_movie_id: Option<i64>,
    wanted_series_id: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
    wanted_album_id: Option<i64>,
    save_path: Option<String>,
    files: Option<String>,
    attempts: i64,
    /// For a season pack taken in part, the episodes of its season it was taken for.
    episodes: Option<String>,
}

impl Row {
    /// The search the download was for: its movie, or its season or episode.
    fn target(&self) -> Option<Target> {
        match (self.wanted_movie_id, self.wanted_series_id, self.season) {
            (Some(id), _, _) => Some(Target::Movie(id)),
            (None, Some(id), Some(season)) => Some(Target::Series {
                id,
                season,
                episode: self.episode,
            }),
            _ => None,
        }
    }
}

/// Where a download goes and what's copied.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The library the folder is in.
    pub(crate) root: PathBuf,
    /// The folder the files go in.
    pub(crate) dir: PathBuf,
    pub(crate) files: Vec<Planned>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub(crate) remote: String,
    pub(crate) size: u64,
    /// The folder below the plan's it goes in (an album's disc folder), or "".
    pub(crate) folder: String,
    pub(crate) name: String,
}

/// Copies one finished download home, checks a movie or episode runs as long as the title
/// (with `fixes`' ffprobe) before it's put in place, fixes an album's tracks when `fixes` is
/// given, and records how it went. Returns the title to search for again when the download
/// proved not to be it.
pub async fn transfer(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    fixes: Option<&Fixes>,
    id: i64,
) -> anyhow::Result<Option<Target>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT title, wanted_movie_id, wanted_series_id, season, episode, wanted_album_id,
                save_path, files, attempts, episodes
         FROM downloads WHERE id = ? AND state = 'completed' AND held IS NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(None) };
    if picking::reserved(&row, seedbox) {
        let stop = Stop::Fail("this folder is reserved for streaming".into());
        finish(pool, id, row.attempts, Err(stop)).await?;
        return Ok(None);
    }
    if let Some(book) = books::for_book(pool, id).await? {
        books::transfer(pool, seedbox, id, &row, book).await?;
        return Ok(None);
    }
    if let Some(comic) = comics::for_comic(pool, id).await? {
        comics::transfer(pool, seedbox, id, &row, comic).await?;
        return Ok(None);
    }
    let plan = match plan(pool, seedbox, &row).await? {
        Ok(plan) => plan,
        Err(stop) => {
            finish(pool, id, row.attempts, Err(stop)).await?;
            return Ok(None);
        }
    };
    let expected = verify::expected(pool, &row).await?;
    let needs = needs::needed(pool, &row).await?;
    let check = (expected.is_some() || needs.is_some()).then(|| verify::Check {
        expected,
        needs,
        ffprobe: fixes.map(|f| f.tools.ffprobe.clone()),
        measured: std::sync::Mutex::new(None),
    });
    if let Some(waiting) = waiting_for(&plan.root) {
        finish(pool, id, row.attempts, Err(waiting)).await?;
        return Ok(None);
    }
    let claimed = sqlx::query(
        "UPDATE downloads SET state = 'transferring', message = 'connecting to the download server', updated_at = ?
         WHERE id = ? AND state = 'completed'",
    )
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if claimed == 0 {
        return Ok(None);
    }
    let outcome = match copy_all(pool, seedbox, id, &plan, check.as_ref()).await {
        Ok(aside) => match (row.wanted_album_id, fixes) {
            (Some(album), Some(fixes)) => fix(pool, fixes, id, album, &plan).await,
            _ if aside.is_empty() => Ok("in the library".to_owned()),
            _ => Ok(format!(
                "in the library, except what may be another episode: {}",
                aside.join("; ")
            )),
        },
        Err(stop) => Err(stop),
    };
    let not_the_title = matches!(outcome, Err(Stop::NotTheTitle(_) | Stop::Unsuitable(_)));
    // What won't be retried leaves no part files, and no empty folders it made.
    if matches!(
        outcome,
        Err(Stop::Fail(_) | Stop::NotTheTitle(_) | Stop::Unsuitable(_) | Stop::Held(_))
    ) {
        clean_up(pool, id).await;
    }
    count_check(pool, &row, id, &outcome, check.as_ref()).await?;
    finish(
        pool,
        id,
        row.attempts,
        outcome.map(|note| (plan.dir.clone(), note)),
    )
    .await?;
    Ok(not_the_title.then(|| row.target()).flatten())
}

/// What a copy into the library at `root` waits on: that library not responding. Nothing is
/// started into it until it answers again.
pub(crate) fn waiting_for(root: &Path) -> Option<Stop> {
    crate::library::health::down_at(root).map(|down| Stop::Wait(waiting(&down)))
}

/// A download's message while it waits for its library.
pub(crate) fn waiting(down: &crate::library::health::Down) -> String {
    format!(
        "waiting: {} ({}); the copy starts once it answers",
        down.saying(),
        down.why
    )
}

/// Fixes the album's tracks just placed ([`album_fix`]), and only those, before the download
/// counts as imported.
pub(crate) async fn fix(
    pool: &SqlitePool,
    fixes: &Fixes,
    id: i64,
    album: i64,
    plan: &Plan,
) -> Result<String, Stop> {
    sqlx::query(
        "UPDATE downloads SET message = 'measuring and tagging', updated_at = ? WHERE id = ?",
    )
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await
    .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
    let tracks: Vec<PathBuf> = plan
        .files
        .iter()
        .filter(|f| has_extension(&f.name, AUDIO_EXTENSIONS))
        .map(|f| plan.dir.join(&f.folder).join(&f.name))
        .collect();
    let has_cover = plan.files.iter().any(|f| is_cover(&f.name));
    album_fix::fix(pool, fixes, id, album, &plan.dir, &tracks, has_cover)
        .await
        .map_err(Stop::Retry)
}

pub(crate) async fn finish(
    pool: &SqlitePool,
    id: i64,
    attempts: i64,
    outcome: Result<(PathBuf, String), Stop>,
) -> anyhow::Result<()> {
    let now = unix_now();
    match outcome {
        Ok((dir, message)) => {
            // So the new files show up now rather than at the next scheduled scan: only the
            // folder they went into is scanned, which wakes no other disk.
            crate::library::ask_scan_of(pool, &dir).await?;
            // A pack of several seasons goes on to its next.
            if seasons::queue_next(pool, id, &message).await?.is_some() {
                return Ok(());
            }
            sqlx::query(
                "UPDATE downloads SET state = 'imported', destination = ?, attempts = 0, next_attempt_at = NULL,
                     message = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(dir.to_string_lossy().into_owned())
            .bind(message)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
        Err(Stop::Wait(why)) => {
            sqlx::query(
                "UPDATE downloads SET state = 'completed', next_attempt_at = ?, message = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(now + IDLE.as_secs() as i64)
            .bind(why)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
        Err(Stop::Retry(why)) if attempts + 1 >= MAX_ATTEMPTS => {
            sqlx::query(
                "UPDATE downloads SET state = 'failed', message = ?, updated_at = ? WHERE id = ?",
            )
            .bind(format!("gave up after {MAX_ATTEMPTS} tries: {why}"))
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
        Err(Stop::Retry(why)) => {
            let wait = (60i64 << attempts.clamp(0, 20)).min(MAX_BACKOFF);
            sqlx::query(
                "UPDATE downloads SET state = 'completed', attempts = attempts + 1, next_attempt_at = ?,
                     message = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(now + wait)
            .bind(format!("{why}; trying again in {} minutes", wait / 60))
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
        Err(stop @ (Stop::NotTheTitle(_) | Stop::Unsuitable(_) | Stop::Held(_))) => {
            crate::blocklist::add(pool, crate::blocklist::From::Download(id)).await?;
            let message = match stop {
                Stop::Held(why) => format!(
                    "nothing more put in the library, as it may be another title: {why}; the release is blocklisted"
                ),
                Stop::Unsuitable(why) => {
                    format!("not put in the library: {why}; the release is blocklisted")
                }
                Stop::NotTheTitle(why) | Stop::Retry(why) | Stop::Wait(why) | Stop::Fail(why) => {
                    format!(
                        "not put in the library, as it may be another title: {why}; the release is blocklisted"
                    )
                }
            };
            sqlx::query(
                "UPDATE downloads SET state = 'failed', message = ?, updated_at = ? WHERE id = ?",
            )
            .bind(message)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
        Err(Stop::Fail(why)) => {
            // A pack of several seasons whose season can't be brought home goes on to its next.
            if seasons::queue_next(pool, id, &why).await?.is_some() {
                return Ok(());
            }
            sqlx::query(
                "UPDATE downloads SET state = 'failed', message = ?, updated_at = ? WHERE id = ?",
            )
            .bind(why)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
