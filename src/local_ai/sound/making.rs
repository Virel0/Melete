//! Reading tracks for search by sound, in the background: each track present with no vector
//! from the current sound encoder for the file as it is now is decoded with ffmpeg at a few
//! places ([`super::windows`]), ten seconds at a time, and the encoder's vectors of those
//! stretches are averaged into the track's. Kept against the file's size and time, so each
//! version of a file is read once per model; one that can't be read is tried again after a
//! week.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;

use super::super::catalogue::Model;
use super::{LONGEST, RATE, WINDOW};

/// How long to wait while a video is transcoded before looking again.
const WAIT: Duration = Duration::from_secs(30);

/// A failure is tried again after this long, in case it was the disk and not the file.
const RETRY_FAILED_AFTER: i64 = 7 * 24 * 3600;

/// The longest ffmpeg may take to decode one window.
const DECODE_LIMIT: Duration = Duration::from_secs(120);

/// What turns sound into a vector: the sound encoder ([`super::model::SoundModel`]), or a
/// stand-in in tests.
pub trait Hearer: Send + Sync + 'static {
    /// The unit-length vector of up to ten seconds of mono sound at [`RATE`], from -1 to 1.
    /// Blocking: run it off the async threads.
    ///
    /// # Errors
    ///
    /// When the model fails.
    fn embed(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>>;
}

/// A track to read.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    /// Its id.
    pub track_id: i64,
    /// Its file's size and time, which its vector is kept against.
    pub size: i64,
    /// Its file's time.
    pub modified_at: i64,
    /// Where its file is.
    pub path: PathBuf,
    /// How long it plays, when known.
    pub seconds: Option<f64>,
}

/// The tracks present with no vector from `model` for their file as it is now, newest first. A
/// failure is due again after a week.
///
/// # Errors
///
/// When the database can't be read.
pub async fn due(pool: &SqlitePool, model: &str) -> sqlx::Result<Vec<Due>> {
    let rows: Vec<(i64, i64, i64, String, String, Option<f64>)> = sqlx::query_as(
        "SELECT t.id, t.size, t.modified_at, l.path, t.rel_path,
                coalesce(t.duration_seconds, (SELECT p.duration_seconds FROM music_track_probes p
                    WHERE p.track_id = t.id AND p.size = t.size
                      AND p.modified_at = t.modified_at))
           FROM music_tracks t JOIN libraries l ON l.id = t.library_id
          WHERE t.missing_since IS NULL
            AND NOT EXISTS (SELECT 1 FROM music_track_sound_vectors v
                             WHERE v.track_id = t.id AND v.size = t.size
                               AND v.modified_at = t.modified_at AND v.model = ?1
                               AND (v.vector IS NOT NULL OR v.made_at > ?2))
          ORDER BY t.id DESC",
    )
    .bind(model)
    .bind(crate::db::unix_now() - RETRY_FAILED_AFTER)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(track_id, size, modified_at, root, rel_path, seconds)| Due {
                track_id,
                size,
                modified_at,
                path: Path::new(&root).join(rel_path),
                seconds,
            },
        )
        .collect())
}

/// Keeps `track`'s vector from `model`, or why it couldn't be read, in place of what was kept
/// for it before.
///
/// # Errors
///
/// When the database can't be written.
pub async fn keep(
    pool: &SqlitePool,
    model: &str,
    track: &Due,
    read: Result<&[f32], &str>,
) -> sqlx::Result<()> {
    let (vector, error) = match read {
        Ok(vector) => (Some(super::super::vectors::to_blob(vector)), None),
        Err(why) => (None, Some(why)),
    };
    sqlx::query(
        "INSERT INTO music_track_sound_vectors
             (track_id, size, modified_at, model, vector, error, made_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (track_id) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, model = excluded.model,
             vector = excluded.vector, error = excluded.error, made_at = excluded.made_at",
    )
    .bind(track.track_id)
    .bind(track.size)
    .bind(track.modified_at)
    .bind(model)
    .bind(vector)
    .bind(error)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}

/// With search by sound on, gives every track [`due`] its vector from `model`, made by `load`
/// (given the thread count) only when one is due, waiting while `busy` says a video is
/// transcoded. Stops when search by sound or the local AI is turned off. How many tracks were
/// given one.
///
/// # Errors
///
/// When the database can't be read or written, or the model can't be made.
pub async fn embed_all<H, L, B>(
    pool: &SqlitePool,
    ffmpeg: &Path,
    model: &Model,
    load: L,
    busy: B,
) -> anyhow::Result<usize>
where
    H: Hearer,
    L: FnOnce(usize) -> anyhow::Result<H> + Send + 'static,
    B: Fn() -> bool,
{
    if !super::on(pool).await? {
        return Ok(0);
    }
    let due = due(pool, model.id).await?;
    if due.is_empty() {
        return Ok(0);
    }
    let threads = super::super::threads(pool).await?;
    let hearer = Arc::new(tokio::task::spawn_blocking(move || load(threads)).await??);
    let pace = crate::jobs::pace::Pace::start(
        "sound-vectors",
        "reading tracks for search by sound",
        due.len(),
    );
    let mut made = 0;
    for track in &due {
        while busy() {
            tokio::time::sleep(WAIT).await;
            if !super::on(pool).await? {
                return Ok(made);
            }
        }
        if !super::on(pool).await? {
            return Ok(made);
        }
        // A file not there now (its disk not mounted, say) is looked at again next time.
        if tokio::fs::metadata(&track.path).await.is_err() {
            continue;
        }
        let item = pace.item();
        match hear(&hearer, ffmpeg, track).await {
            Ok(vector) => {
                keep(pool, model.id, track, Ok(&vector)).await?;
                made += 1;
            }
            Err(why) => {
                tracing::warn!(
                    track = track.track_id,
                    error = why,
                    "a track couldn't be read for search by sound"
                );
                item.failed();
                keep(pool, model.id, track, Err(&why)).await?;
            }
        }
    }
    pace.finish();
    Ok(made)
}

/// `track`'s vector: each of its windows decoded with `ffmpeg` and read by `hearer`, averaged.
///
/// # Errors
///
/// Why it couldn't be read: ffmpeg's word, the model's, or no sound at all.
pub async fn hear<H: Hearer>(
    hearer: &Arc<H>,
    ffmpeg: &Path,
    track: &Due,
) -> Result<Vec<f32>, String> {
    let mut vectors = Vec::new();
    for start in super::windows(track.seconds) {
        let samples = decode(ffmpeg, &track.path, start).await?;
        if samples.is_empty() {
            continue;
        }
        let hearer = hearer.clone();
        let vector = tokio::task::spawn_blocking(move || hearer.embed(&samples))
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| format!("{err:#}"))?;
        vectors.push(vector);
    }
    if vectors.is_empty() {
        return Err("no sound could be decoded".to_owned());
    }
    super::mean(&vectors).ok_or_else(|| "the sound encoder's vectors didn't agree".to_owned())
}

/// Up to [`WINDOW`] seconds of `file`'s first audio track from `start` seconds in, as mono
/// samples at [`RATE`]; none past its end.
///
/// # Errors
///
/// ffmpeg's word, when it can't decode them.
pub async fn decode(ffmpeg: &Path, file: &Path, start: f64) -> Result<Vec<f32>, String> {
    let mut input = std::ffi::OsString::from("file:");
    input.push(file);
    let run = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        .args([
            "-ss",
            &format!("{:.3}", start.max(0.0)),
            "-t",
            &WINDOW.to_string(),
            "-i",
        ])
        .arg(input)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1"])
        .args(["-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(DECODE_LIMIT, run).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => return Err(format!("ffmpeg didn't start: {err}")),
        Err(_) => return Err("ffmpeg took too long to decode the audio".to_owned()),
    };
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.trim();
        return Err(if said.is_empty() {
            "ffmpeg couldn't decode the audio".to_owned()
        } else {
            said.chars().take(200).collect()
        });
    }
    Ok(output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .take(LONGEST)
        .map(|b| f32::from_le_bytes(*b).clamp(-1.0, 1.0))
        .collect())
}
