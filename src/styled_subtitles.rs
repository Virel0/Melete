//! Styled (ASS/SSA) subtitles for anime episodes that have none, fetched only when an admin
//! asks, from the feed at the address entered in Settings ([`feed`]); nothing runs on a
//! schedule. The video is never touched and nothing is written into the library: what's fetched
//! is kept in Melete's data folder ([`keeping`]) and offered beside the file's own tracks.
//!
//! A fetched script is kept only when it's this episode's: its release and file are named for
//! the series and episode, and its timing fits the video ([`fit`]), checked against the file's
//! own plain subtitles, or else the speech the local AI hears in it. When neither is there, or
//! nothing fits, nothing is kept and the ask says why.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use sqlx::SqlitePool;

mod asking;
pub mod ass;
pub mod feed;
mod finding;
pub mod fit;
pub mod keeping;
mod naming;
mod reference;

pub use asking::*;
pub use keeping::*;

/// What fetching needs besides the feed.
#[derive(Clone)]
pub struct Tools {
    pub pool: SqlitePool,
    pub ffmpeg: PathBuf,
    /// The data folder's subtitles folder.
    pub subtitles: PathBuf,
    /// The local AI's models folder, for hearing speech.
    #[cfg_attr(
        not(feature = "local-ai"),
        allow(
            dead_code,
            reason = "speech is heard only in a build with the local AI"
        )
    )]
    pub models: PathBuf,
    /// The files being fetched or removed now.
    pub claims: Claims,
}

/// An episode in the library, as fetching for it needs it.
#[derive(Debug, Clone)]
pub struct Episode {
    pub file_id: i64,
    pub size: i64,
    pub modified_at: i64,
    pub video: PathBuf,
    /// Its series' names: the folder's, then TMDB's when it differs.
    pub titles: Vec<String>,
    pub season: i64,
    pub episode: i64,
    pub absolute: Option<i64>,
    pub probe: crate::probe::MediaInfo,
}

/// What came of asking for one episode.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Kept,
    /// Nothing found fits, and why.
    Refused(String),
    /// The feed or a file couldn't be read, and which.
    Failed(String),
}

/// When this run of Melete started: an ask left waiting from before it was cut short.
pub static STARTED: LazyLock<i64> = LazyLock::new(crate::db::unix_now);

/// One fetch at a time: each reads a video and asks the feed in turn.
static ONE_AT_A_TIME: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

/// The files a fetch or a removal is working on now: one set for the server, shared by the
/// fetches it starts and the removals it's asked for.
#[derive(Clone, Default)]
pub struct Claims(std::sync::Arc<std::sync::Mutex<std::collections::HashSet<i64>>>);

impl Claims {
    /// Claims `file_id` when nothing else has it.
    pub fn try_take(&self, file_id: i64) -> Option<Claim> {
        let taken = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(file_id);
        // Made only once it's ours: dropping one lets go of the file.
        taken.then(|| Claim {
            claims: self.clone(),
            file_id,
        })
    }

    /// Claims `file_id`, waiting for whatever has it.
    pub async fn take(&self, file_id: i64) -> Claim {
        loop {
            if let Some(claim) = self.try_take(file_id) {
                return claim;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

/// A file claimed by a fetch or a removal, so the other waits: let go when dropped.
pub struct Claim {
    claims: Claims,
    file_id: i64,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.file_id);
    }
}

/// The feed's address, when one is set.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn address(pool: &SqlitePool) -> sqlx::Result<Option<String>> {
    Ok(crate::settings::value(pool, feed::SETTING)
        .await?
        .filter(|a| !a.trim().is_empty()))
}

/// Looks for styled subtitles for each of `files` in turn (already marked waiting by
/// [`ask`]), keeping what fits and noting what came of each. Asks nothing when no feed address
/// is set: each is then refused.
pub async fn run(tools: Tools, files: Vec<i64>) {
    let _turn = ONE_AT_A_TIME.lock().await;
    for file_id in files {
        let _claim = tools.claims.take(file_id).await;
        let outcome = match address(&tools.pool).await {
            Ok(Some(set)) => match feed::Feed::new(&set) {
                Ok(feed) => find(&tools, &feed, file_id).await,
                Err(err) => Outcome::Failed(format!("{err:#}")),
            },
            Ok(None) => Outcome::Refused("no styled subtitles feed address is set".to_owned()),
            Err(err) => Outcome::Failed(format!("the settings couldn't be read: {err}")),
        };
        if let Outcome::Failed(why) = &outcome {
            tracing::warn!(
                file = file_id,
                error = why,
                "styled subtitles couldn't be fetched"
            );
        }
        if let Err(err) = answer(&tools.pool, file_id, &outcome).await {
            tracing::warn!(file = file_id, error = %err, "couldn't note a styled subtitles ask");
        }
    }
}

/// Looks for styled subtitles for file `file_id` at `feed` and keeps what fits.
pub async fn find(tools: &Tools, feed: &feed::Feed, file_id: i64) -> Outcome {
    let episode = match episode(&tools.pool, file_id).await {
        Ok(Some(episode)) => episode,
        Ok(None) => {
            return Outcome::Refused(
                "it isn't an anime episode in the library that has been read yet".to_owned(),
            );
        }
        Err(err) => return Outcome::Failed(format!("the database couldn't be read: {err}")),
    };
    // What the timing is checked against comes first: without it, nothing is asked.
    let reference = match reference::of(tools, &episode).await {
        Ok(reference) => reference,
        Err(why) => return Outcome::Refused(why),
    };
    let languages = match wanted_languages(&tools.pool).await {
        Ok(languages) => languages,
        Err(err) => return Outcome::Failed(format!("the database couldn't be read: {err}")),
    };
    finding::find(tools, feed, &episode, &reference, &languages).await
}

/// The episode file `file_id` is, when it's an anime episode present in the library and probed
/// as it is now.
async fn episode(pool: &SqlitePool, file_id: i64) -> anyhow::Result<Option<Episode>> {
    type Row = (
        i64,
        i64,
        String,
        String,
        String,
        Option<String>,
        i64,
        i64,
        Option<i64>,
        String,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT f.size, f.modified_at, l.path, f.rel_path, s.parsed_title, t.name,
                f.season, f.episode, f.absolute_episode, p.info
         FROM media_files f
         JOIN series s ON s.id = f.series_id
         JOIN libraries l ON l.id = f.library_id
         JOIN media_probes p ON p.file_id = f.id AND p.size = f.size
              AND p.modified_at = f.modified_at AND p.info IS NOT NULL
         LEFT JOIN tmdb_series t ON t.tmdb_id = s.match_tmdb_id
         WHERE f.id = ? AND f.missing_since IS NULL AND f.season > 0 AND f.episode IS NOT NULL
           AND (l.category IS 'anime' OR EXISTS (SELECT 1 FROM wanted_series w
                WHERE w.series_id = s.id AND w.series_type = 'anime'))",
    )
    .bind(file_id)
    .fetch_optional(pool)
    .await?;
    let Some((size, modified_at, root, rel, folder, tmdb, season, episode, absolute, info)) = row
    else {
        return Ok(None);
    };
    let Ok(probe) = serde_json::from_str(&info) else {
        return Ok(None);
    };
    let mut titles = vec![folder];
    if let Some(tmdb) = tmdb.filter(|t| !titles.iter().any(|f| same_title(f, t))) {
        titles.push(tmdb);
    }
    Ok(Some(Episode {
        file_id,
        size,
        modified_at,
        video: Path::new(&root).join(rel),
        titles,
        season,
        episode,
        absolute,
        probe,
    }))
}

/// Whether two titles are the same as titles are compared.
fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (crate::search::comparable(a), crate::search::comparable(b));
    !a.is_empty() && a == b
}

/// The subtitle languages people chose for anime (or for everything, without a choice for
/// anime), most chosen first, then English: the order tracks are tried in.
///
/// # Errors
///
/// When the database can't be read.
pub async fn wanted_languages(pool: &SqlitePool) -> sqlx::Result<Vec<crate::languages::Language>> {
    let chosen: Vec<(String,)> = sqlx::query_as(
        "WITH lists AS (
             SELECT subtitle_languages AS list FROM user_kind_languages WHERE kind = 'anime'
             UNION ALL
             SELECT u.subtitle_languages FROM user_languages u
              WHERE NOT EXISTS (SELECT 1 FROM user_kind_languages k
                                 WHERE k.user_id = u.user_id AND k.kind = 'anime'))
         SELECT j.value FROM lists, json_each(lists.list) j
          WHERE j.type = 'text'
          GROUP BY j.value ORDER BY count(*) DESC, min(j.key), j.value",
    )
    .fetch_all(pool)
    .await?;
    let mut languages: Vec<crate::languages::Language> = Vec::new();
    let english = crate::languages::Language::parse("en");
    for language in chosen
        .iter()
        .filter_map(|(code,)| crate::languages::Language::parse(code))
        .chain(english)
    {
        if !languages.contains(&language) {
            languages.push(language);
        }
    }
    Ok(languages)
}

#[cfg(test)]
pub(crate) mod tests;
