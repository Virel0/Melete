//! Making subtitles in the background: each video that has none is decoded with ffmpeg a few
//! minutes of audio at a time, its speech found and read, and the lines kept as a WebVTT file.
//! What came of each video is kept against its size and time ([`Outcome`]), so it's read once
//! per version of the file and per model, and a video with subtitles beside it is listed once.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;

pub use hearing::*;

use super::super::catalogue::Model;
use super::{Cue, Joined, RATE, spans};
use crate::probe::MediaInfo;

/// How much audio is read at a time: five minutes.
const BLOCK: usize = 5 * 60 * RATE;

/// How much speech the language is heard from, when the track has no tag the model knows.
const HEARD_FOR_LANGUAGE: usize = 30 * RATE;

/// How long to wait while a video is transcoded before looking again.
const WAIT: Duration = Duration::from_secs(30);

/// A failure is tried again after this long, in case it was the disk and not the file.
const RETRY_FAILED_AFTER: i64 = 7 * 24 * 3600;

/// What reads a recording: the models ([`super::model::SpeechModel`]), or a stand-in in tests.
/// Every method blocks: run them off the async threads.
pub trait Listener: Send + Sync + 'static {
    /// One probability of speech for each [`super::CHUNK`] of `samples` (16 kHz, from -1 to 1).
    ///
    /// # Errors
    ///
    /// When the model fails.
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>>;

    /// The languages the model knows, as two-letter codes where there's one.
    fn languages(&self) -> Vec<&'static str>;

    /// The place in [`Self::languages`] of the language most likely spoken in `samples`.
    ///
    /// # Errors
    ///
    /// When the model fails.
    fn language(&self, samples: &[f32]) -> anyhow::Result<usize>;

    /// The lines said in `joined`, in `language`, placed in seconds of the recording it was
    /// joined from.
    ///
    /// # Errors
    ///
    /// When the model fails.
    fn cues(&self, joined: &Joined, language: usize) -> anyhow::Result<Vec<Cue>>;
}

impl<L: Listener> Listener for Arc<L> {
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        (**self).speech(samples)
    }

    fn languages(&self) -> Vec<&'static str> {
        (**self).languages()
    }

    fn language(&self, samples: &[f32]) -> anyhow::Result<usize> {
        (**self).language(samples)
    }

    fn cues(&self, joined: &Joined, language: usize) -> anyhow::Result<Vec<Cue>> {
        (**self).cues(joined, language)
    }
}

/// What came of a video, as kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Subtitles were made.
    Made,
    /// No one speaks in it.
    Silent,
    /// It has subtitles beside it, so none are made.
    Beside,
    /// It couldn't be read.
    Failed,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::Silent => "silent",
            Self::Beside => "beside",
            Self::Failed => "failed",
        }
    }
}

/// A video without subtitles, to make them for.
#[derive(Debug, Clone)]
pub struct Due {
    /// Its file's id.
    pub file_id: i64,
    /// Its size and time, which what's made is kept against.
    pub size: i64,
    /// Its time.
    pub modified_at: i64,
    /// Where it is.
    pub path: PathBuf,
    /// What ffprobe found in it.
    pub info: MediaInfo,
}

/// The videos present with an audio track and no subtitles inside them, none fetched, and
/// nothing made yet by `model` (or found beside them) for them as they are now; newest first.
/// A failure is due again after a week.
///
/// # Errors
///
/// When the database can't be read.
pub async fn due(pool: &SqlitePool, model: &str) -> sqlx::Result<Vec<Due>> {
    let rows: Vec<(i64, i64, i64, String, String)> = sqlx::query_as(
        "SELECT f.id, f.size, f.modified_at, l.path || '/' || f.rel_path, p.info
           FROM media_files f
           JOIN libraries l ON l.id = f.library_id
           JOIN media_probes p ON p.file_id = f.id AND p.size = f.size
                AND p.modified_at = f.modified_at
          WHERE f.missing_since IS NULL AND p.info IS NOT NULL
            AND json_array_length(p.info, '$.subtitles') = 0
            AND json_array_length(p.info, '$.audio') > 0
            AND NOT EXISTS (SELECT 1 FROM opensubtitles_fetched o WHERE o.file_id = f.id
                              AND o.size = f.size AND o.modified_at = f.modified_at)
            AND NOT EXISTS (SELECT 1 FROM machine_subtitles m WHERE m.file_id = f.id
                              AND m.size = f.size AND m.modified_at = f.modified_at
                              AND (m.outcome = 'beside'
                                   OR (m.model = ?1 AND (m.outcome <> 'failed'
                                                         OR m.made_at > ?2))))
          ORDER BY f.id DESC",
    )
    .bind(model)
    .bind(crate::db::unix_now() - RETRY_FAILED_AFTER)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(file_id, size, modified_at, path, info)| {
            Some(Due {
                file_id,
                size,
                modified_at,
                path: PathBuf::from(path),
                info: serde_json::from_str(&info).ok()?,
            })
        })
        .collect())
}

/// Where the subtitles made for a version of a file are kept, under the data folder's
/// `subtitles` folder.
pub fn path(subtitles: &Path, file_id: i64, size: i64, modified_at: i64) -> PathBuf {
    subtitles
        .join("machine")
        .join(format!("{file_id}-{size}-{modified_at}.vtt"))
}

/// Keeps what came of `video` for `model` (none for subtitles beside it), replacing what came
/// of it before, and the subtitles' file when lines were heard.
///
/// # Errors
///
/// When the file can't be written or the database can't be.
pub async fn keep(
    pool: &SqlitePool,
    subtitles: &Path,
    video: &Due,
    model: Option<&str>,
    heard: &Heard,
) -> anyhow::Result<()> {
    let (outcome, language, cues, error) = match heard {
        Heard::Lines(cues, language) => (Outcome::Made, Some(*language), cues.len(), None),
        Heard::Nothing if model.is_none() => (Outcome::Beside, None, 0, None),
        Heard::Nothing => (Outcome::Silent, None, 0, None),
        Heard::Failed(why) => (Outcome::Failed, None, 0, Some(why.as_str())),
        Heard::Stopped => return Ok(()),
    };
    let file = path(subtitles, video.file_id, video.size, video.modified_at);
    if let (Heard::Lines(lines, _), Some(model)) = (heard, model) {
        write(&file, &super::webvtt(lines, model)).await?;
    } else {
        remove(&file).await?;
    }
    sqlx::query(
        "INSERT INTO machine_subtitles
             (file_id, size, modified_at, outcome, model, language, cues, error, made_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (file_id) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, outcome = excluded.outcome,
             model = excluded.model, language = excluded.language, cues = excluded.cues,
             error = excluded.error, made_at = excluded.made_at",
    )
    .bind(video.file_id)
    .bind(video.size)
    .bind(video.modified_at)
    .bind(outcome.as_str())
    .bind(model)
    .bind(language)
    .bind(i64::try_from(cues).unwrap_or(i64::MAX))
    .bind(error)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}

/// Writes `text` to `file` whole: to a file beside it first, then moved into place.
async fn write(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        tokio::fs::create_dir_all(folder).await?;
    }
    let part = file.with_extension("vtt.part");
    tokio::fs::write(&part, text).await?;
    tokio::fs::rename(&part, file).await
}

async fn remove(file: &Path) -> std::io::Result<()> {
    match tokio::fs::remove_file(file).await {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Forgets what was made for files that are gone or have changed since, and removes their
/// subtitles: how many.
///
/// # Errors
///
/// When the database can't be read or written, or a file can't be removed.
pub async fn forget_outdated(pool: &SqlitePool, subtitles: &Path) -> anyhow::Result<usize> {
    let outdated: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT m.file_id, m.size, m.modified_at FROM machine_subtitles m
           LEFT JOIN media_files f ON f.id = m.file_id
          WHERE f.id IS NULL OR f.missing_since IS NOT NULL
             OR f.size <> m.size OR f.modified_at <> m.modified_at",
    )
    .fetch_all(pool)
    .await?;
    for &(file_id, size, modified_at) in &outdated {
        remove(&path(subtitles, file_id, size, modified_at)).await?;
        sqlx::query(
            "DELETE FROM machine_subtitles WHERE file_id = ? AND size = ? AND modified_at = ?",
        )
        .bind(file_id)
        .bind(size)
        .bind(modified_at)
        .execute(pool)
        .await?;
    }
    Ok(outdated.len())
}

/// The speech-to-text model subtitles are made with now: none while the local AI or
/// subtitles are off.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn wanted(pool: &SqlitePool) -> sqlx::Result<Option<Model>> {
    if !super::super::on(pool).await? {
        return Ok(None);
    }
    let chosen = crate::settings::value(pool, super::SUBTITLES_SETTING).await?;
    Ok(super::chosen_model(chosen.as_deref()))
}

/// Makes subtitles for every video [`due`], with the model chosen, made by `load` (given it
/// and the thread count) only when one is due: videos with subtitles beside them are noted
/// first, without it. Stops when the local AI or subtitles are turned off, or another model
/// chosen. How many videos were given subtitles.
///
/// # Errors
///
/// When the database can't be read or written, a file can't be, or the model can't be made.
pub async fn make_all<L, F, B>(
    pool: &SqlitePool,
    subtitles: &Path,
    ffmpeg: &Path,
    load: F,
    busy: B,
) -> anyhow::Result<usize>
where
    L: Listener,
    F: FnOnce(Model, usize) -> anyhow::Result<L> + Send + 'static,
    B: Fn() -> bool,
{
    forget_outdated(pool, subtitles).await?;
    let Some(model) = wanted(pool).await? else {
        return Ok(0);
    };
    let mut todo = Vec::new();
    for video in due(pool, model.id).await? {
        let folder = video.path.clone();
        match tokio::task::spawn_blocking(move || crate::subtitles::sidecars(&folder)).await? {
            Ok(beside) if !beside.is_empty() => {
                keep(pool, subtitles, &video, None, &Heard::Nothing).await?;
            }
            Ok(_) => todo.push(video),
            // Its folder can't be read now; it's looked at again next time.
            Err(_) => {}
        }
    }
    if todo.is_empty() {
        return Ok(0);
    }
    let threads = super::super::threads(pool).await?;
    let listener = Arc::new(tokio::task::spawn_blocking(move || load(model, threads)).await??);
    let still = || async { wanted(pool).await.ok().flatten().map(|m| m.id) == Some(model.id) };
    let mut made = 0;
    for video in todo {
        let heard = hear(listener.clone(), ffmpeg, &video, &busy, still).await;
        if heard == Heard::Stopped {
            break;
        }
        if let Heard::Failed(why) = &heard {
            tracing::warn!(
                file = video.file_id,
                error = why,
                "subtitles couldn't be made"
            );
        }
        keep(pool, subtitles, &video, Some(model.id), &heard).await?;
        made += usize::from(matches!(heard, Heard::Lines(..)));
    }
    Ok(made)
}

mod hearing;
#[cfg(test)]
mod tests;
