//! Hearing an audiobook: each part decoded with ffmpeg and read by the local speech to text a
//! few minutes at a time, its lines and pauses kept as they come. A book takes from minutes to
//! days, so it carries on where it stopped, after a restart too.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::SqlitePool;

use crate::local_ai::catalogue::SPEECH_TO_TEXT;
use crate::local_ai::subtitles::making::{Listener, decoder, fill, listen, read_all, samples};
use crate::local_ai::subtitles::{CHUNK, Cue, Joined, RATE, tagged_language};

/// How much audio is read at a time: five minutes.
const BLOCK: usize = 5 * 60 * RATE;
/// How long to wait while a video is transcoded before looking again.
const WAIT: Duration = Duration::from_secs(30);
/// A failure is tried again after this long, in case it was the disk and not the file.
const RETRY_FAILED_AFTER: i64 = 7 * 24 * 3600;
/// Voice activity under this is nobody speaking…
const QUIET: f32 = 0.35;
/// …and a pause, when it's at least this many samples long.
const SHORTEST_PAUSE: usize = RATE / 5;

/// An audiobook to hear, as its files are now.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Audiobook {
    pub id: i64,
    size: i64,
    modified_at: i64,
    root: String,
    rel_path: String,
    language: Option<String>,
}

/// What came of hearing one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// All of it is heard.
    Heard,
    /// It couldn't be read: ffmpeg's or the model's word.
    Failed(String),
    /// It's no longer wanted: it carries on from there when it is again.
    Stopped,
}

/// The audiobooks with an ebook of the same work that `model` (or the large one, which hears
/// better) hasn't heard to the end as they are now: one someone has started, in either, first,
/// then the newest. A failure is due again after a week.
///
/// # Errors
///
/// When the database can't be read.
pub async fn due(pool: &SqlitePool, model: &str) -> sqlx::Result<Vec<Audiobook>> {
    sqlx::query_as(
        "SELECT a.id, a.size, a.modified_at, l.path AS root, a.rel_path, a.language
           FROM book_editions a
           JOIN libraries l ON l.id = a.library_id AND l.kind = 'audiobooks'
          WHERE a.missing_since IS NULL AND a.drm = 0 AND a.read_error IS NULL
            AND EXISTS (SELECT 1 FROM book_audio_parts p WHERE p.edition_id = a.id)
            AND EXISTS (SELECT 1 FROM book_editions e
                          JOIN libraries b ON b.id = e.library_id AND b.kind = 'books'
                         WHERE e.work_id = a.work_id AND e.format = 'epub'
                           AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL)
            AND NOT EXISTS (SELECT 1 FROM audiobook_hearing h
                             WHERE h.edition_id = a.id AND h.size = a.size
                               AND h.modified_at = a.modified_at
                               AND ((h.model IN (?1, ?3) AND h.state = 'heard')
                                    OR (h.model = ?1 AND h.state = 'failed'
                                        AND h.updated_at > ?2)))
          ORDER BY (SELECT max(g.updated_at) FROM book_progress g
                      JOIN book_editions o ON o.id = g.edition_id
                     WHERE o.work_id = a.work_id) DESC NULLS LAST, a.id DESC",
    )
    .bind(model)
    .bind(crate::db::unix_now() - RETRY_FAILED_AFTER)
    .bind(SPEECH_TO_TEXT.id)
    .fetch_all(pool)
    .await
}

/// Where hearing a book is: the part, how far into it, and the language once it's known.
struct At {
    part: i64,
    seconds: f64,
    language: Option<String>,
}

/// Hears `book` with `listener`, which is `model`, from where it stopped: waiting while `busy`
/// says a video is transcoded, and stopping once `still` says it's no longer wanted.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn hear<L, B, S, F>(
    pool: &SqlitePool,
    listener: &Arc<L>,
    ffmpeg: &Path,
    (book, model): (&Audiobook, &str),
    busy: &B,
    still: &S,
) -> anyhow::Result<Outcome>
where
    L: Listener,
    B: Fn() -> bool,
    S: Fn() -> F,
    F: Future<Output = bool>,
{
    let mut at = begin(pool, book, model).await?;
    let parts: Vec<(i64, String)> = sqlx::query_as(
        "SELECT number, name FROM book_audio_parts WHERE edition_id = ? AND number >= ?
         ORDER BY number",
    )
    .bind(book.id)
    .bind(at.part)
    .fetch_all(pool)
    .await?;
    for (number, name) in parts {
        if number != at.part {
            (at.part, at.seconds) = (number, 0.0);
        }
        let whole = Path::new(&book.root).join(&book.rel_path);
        let file = if name.is_empty() {
            whole
        } else {
            whole.join(name)
        };
        let outcome =
            hear_part(pool, listener, ffmpeg, (book, &file), &mut at, busy, still).await?;
        if outcome != Outcome::Heard {
            if let Outcome::Failed(why) = &outcome {
                end(pool, book.id, "failed", Some(why)).await?;
            }
            return Ok(outcome);
        }
    }
    end(pool, book.id, "heard", None).await?;
    Ok(Outcome::Heard)
}

/// Where to carry on with `book`: where it stopped, when that was with the same files and
/// model; else its start, with whatever was heard before forgotten.
async fn begin(pool: &SqlitePool, book: &Audiobook, model: &str) -> sqlx::Result<At> {
    let kept: Option<(i64, f64, Option<String>)> = sqlx::query_as(
        "SELECT part, seconds, language FROM audiobook_hearing
         WHERE edition_id = ? AND size = ? AND modified_at = ? AND model = ?
           AND state = 'hearing'",
    )
    .bind(book.id)
    .bind(book.size)
    .bind(book.modified_at)
    .bind(model)
    .fetch_optional(pool)
    .await?;
    if let Some((part, seconds, language)) = kept {
        return Ok(At {
            part,
            seconds,
            language,
        });
    }
    let mut tx = pool.begin().await?;
    // Times in a file that's no longer there; the smaller model's go on being used until a
    // better one is done.
    sqlx::query(
        "DELETE FROM read_along WHERE audiobook_id = ?1 AND NOT EXISTS
             (SELECT 1 FROM audiobook_hearing
               WHERE edition_id = ?1 AND size = ?2 AND modified_at = ?3)",
    )
    .bind(book.id)
    .bind(book.size)
    .bind(book.modified_at)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM audiobook_hearing WHERE edition_id = ?")
        .bind(book.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO audiobook_hearing
             (edition_id, size, modified_at, model, state, part, seconds, updated_at)
         VALUES (?, ?, ?, ?, 'hearing', 0, 0, ?)",
    )
    .bind(book.id)
    .bind(book.size)
    .bind(book.modified_at)
    .bind(model)
    .bind(crate::db::unix_now())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(At {
        part: 0,
        seconds: 0.0,
        language: None,
    })
}

/// Notes how hearing the audiobook `id` ended.
async fn end(pool: &SqlitePool, id: i64, state: &str, error: Option<&str>) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE audiobook_hearing SET state = ?, error = ?, updated_at = ? WHERE edition_id = ?",
    )
    .bind(state)
    .bind(error)
    .bind(crate::db::unix_now())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Hears the part `file` from where `at` says, keeping what's heard after every block.
async fn hear_part<L, B, S, F>(
    pool: &SqlitePool,
    listener: &Arc<L>,
    ffmpeg: &Path,
    (book, file): (&Audiobook, &PathBuf),
    at: &mut At,
    busy: &B,
    still: &S,
) -> anyhow::Result<Outcome>
where
    L: Listener,
    B: Fn() -> bool,
    S: Fn() -> F,
    F: Future<Output = bool>,
{
    let failed = |why: String| Ok(Outcome::Failed(why));
    let codes = listener.languages();
    let tag = at.language.clone().or_else(|| book.language.clone());
    let mut language = tagged_language(tag.as_deref(), &codes);
    // The first audio track, not a stream by its place: an audiobook's cover is a stream too.
    let mut child = match decoder(ffmpeg, file, "0:a:0") {
        Ok(child) => child,
        Err(err) => return failed(format!("ffmpeg didn't start: {err}")),
    };
    let (Some(mut audio), Some(errors)) = (child.stdout.take(), child.stderr.take()) else {
        return failed("ffmpeg's output couldn't be read".to_owned());
    };
    let said = tokio::spawn(read_all(errors));
    // What's heard already is decoded again and let go: seeking in an MP3 lands only nearby.
    let mut skip = in_samples(at.seconds) * 2;
    let mut bytes = vec![0_u8; BLOCK * 2];
    let mut waiting: Vec<f32> = Vec::new();
    loop {
        let most = if skip > 0 {
            skip.min(bytes.len())
        } else {
            bytes.len()
        };
        let filled = match fill(&mut audio, &mut bytes[..most]).await {
            Ok(filled) => filled,
            Err(err) => return failed(format!("ffmpeg's audio couldn't be read: {err}")),
        };
        let ended = filled < most;
        if skip > 0 && !ended {
            skip -= filled;
            continue;
        }
        if skip == 0 {
            waiting.extend(samples(&bytes[..filled]));
        }
        while busy() {
            tokio::time::sleep(WAIT).await;
            if !still().await {
                return Ok(Outcome::Stopped);
            }
        }
        if !still().await {
            return Ok(Outcome::Stopped);
        }
        let (again, listening) = (std::mem::take(&mut waiting), listener.clone());
        let read =
            tokio::task::spawn_blocking(move || (block(listening, &again, ended, language), again));
        let (found, read) = read.await?;
        let found = match found {
            Ok(found) => found,
            Err(err) => return failed(format!("{err:#}")),
        };
        language = language.or(found.language);
        at.language = language.and_then(|l| codes.get(l)).map(|c| (*c).to_owned());
        keep(pool, book.id, at, &found).await?;
        waiting = read.get(found.used..).unwrap_or_default().to_vec();
        if ended {
            break;
        }
    }
    match child.wait().await {
        Ok(status) if status.success() => Ok(Outcome::Heard),
        Ok(_) => failed(said.await.unwrap_or_default()),
        Err(err) => failed(format!("ffmpeg failed: {err}")),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "seconds of a recording, never negative"
)]
fn in_samples(seconds: f64) -> usize {
    (seconds * RATE as f64).round() as usize
}

#[allow(clippy::cast_precision_loss, reason = "sample counts of a recording")]
fn in_seconds(samples: usize) -> f64 {
    samples as f64 / RATE as f64
}

/// What's heard in one block, in seconds from its start.
struct Found {
    cues: Vec<Cue>,
    /// When nobody speaks.
    pauses: Vec<(f64, f64)>,
    /// How many of its samples were read; the rest start the next block.
    used: usize,
    language: Option<usize>,
}

/// Reads one block, keeping back speech that runs on past it unless the audio has `ended`.
fn block<L: Listener>(
    listener: Arc<L>,
    samples: &[f32],
    ended: bool,
    language: Option<usize>,
) -> anyhow::Result<Found> {
    if samples.is_empty() {
        return Ok(Found {
            cues: Vec::new(),
            pauses: Vec::new(),
            used: 0,
            language,
        });
    }
    let noting = Noting {
        listener,
        speech: Mutex::default(),
    };
    let (cues, used, language) = listen(&noting, samples, ended, language)?;
    let speech = noting
        .speech
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    let pauses = pauses(&speech, used)
        .into_iter()
        .map(|(from, to)| (in_seconds(from), in_seconds(to)))
        .collect();
    Ok(Found {
        cues,
        pauses,
        used,
        language,
    })
}

/// A listener that notes where it heard speech, so the pauses can be told from it as well.
struct Noting<L> {
    listener: Arc<L>,
    speech: Mutex<Vec<f32>>,
}

impl<L: Listener> Listener for Noting<L> {
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        let speech = self.listener.speech(samples)?;
        let mut noted = self.speech.lock().unwrap_or_else(PoisonError::into_inner);
        noted.clone_from(&speech);
        Ok(speech)
    }

    fn languages(&self) -> Vec<&'static str> {
        self.listener.languages()
    }

    fn language(&self, samples: &[f32]) -> anyhow::Result<usize> {
        self.listener.language(samples)
    }

    fn cues(&self, joined: &Joined, language: usize) -> anyhow::Result<Vec<Cue>> {
        self.listener.cues(joined, language)
    }
}

/// Where nobody speaks in the first `samples` samples, from voice activity's `speech` (one for
/// each [`CHUNK`]).
fn pauses(speech: &[f32], samples: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = None;
    for (at, &p) in speech.iter().chain([&1.0]).enumerate() {
        let at = (at * CHUNK).min(samples);
        match from {
            None if p < QUIET => from = Some(at),
            Some(start) if p >= QUIET => {
                if at - start >= SHORTEST_PAUSE {
                    out.push((start, at));
                }
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Keeps what a block starting at `at` gave, and moves `at` past it, both or neither.
async fn keep(pool: &SqlitePool, id: i64, at: &mut At, found: &Found) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    let lines = found.cues.iter().map(|c| (c.start, c.end, Some(&c.text)));
    let pauses = found.pauses.iter().map(|&(from, to)| (from, to, None));
    for (from, to, text) in lines.chain(pauses) {
        sqlx::query(
            "INSERT INTO audiobook_lines (edition_id, part, start_seconds, end_seconds, text)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(at.part)
        .bind(at.seconds + from.max(0.0))
        .bind(at.seconds + to.max(from).max(0.0))
        .bind(text)
        .execute(&mut *tx)
        .await?;
    }
    let seconds = at.seconds + in_seconds(found.used);
    sqlx::query(
        "UPDATE audiobook_hearing SET part = ?, seconds = ?, language = ?, updated_at = ?
         WHERE edition_id = ?",
    )
    .bind(at.part)
    .bind(seconds)
    .bind(&at.language)
    .bind(crate::db::unix_now())
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    at.seconds = seconds;
    Ok(())
}
