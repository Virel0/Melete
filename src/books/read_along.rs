//! An ebook and its audiobook as one: when each sentence of the book is read in the recording,
//! so an app can move between the two at the same sentence and follow along while listening.
//!
//! Off by default (`MELETE_LOCAL_AI_READ_ALONG`). Turned on, each audiobook with an ebook of the
//! same work is heard once by the local speech to text in the background ([`hearing`]), one at a
//! time and never while a video is transcoded, and what was heard is matched to the ebook's
//! sentences ([`matching`]). A recording of another text (an abridgement, a translation) is
//! told apart and given no times. All of it stays in Melete's own database.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;

use crate::books::contents;
use crate::books::shown::{self, Shown};
use crate::local_ai::catalogue::Model;
use crate::local_ai::subtitles::making::Listener;

mod hearing;
mod matching;
mod sentences;

use hearing::Outcome;
use matching::{Line, Time, times};
use sentences::sentences;

/// Which model hears audiobooks (`MELETE_LOCAL_AI_READ_ALONG`).
pub const READ_ALONG_SETTING: &str = "MELETE_LOCAL_AI_READ_ALONG";

/// The choices for [`READ_ALONG_SETTING`]: the first is the default.
pub const READ_ALONG_CHOICES: &[crate::settings::Choice] = &[
    crate::settings::Choice::new("off", "Off"),
    crate::settings::Choice::new(
        "small",
        "The small model: quick, and good in English only (about 400 MB of memory)",
    ),
    crate::settings::Choice::new(
        "large",
        "The large model: slow on a CPU, good in many languages (about 6 GB of memory)",
    ),
];

/// How long reading an ebook may take before its library counts as not responding.
const READING: Duration = Duration::from_secs(120);

/// The speech-to-text model audiobooks are heard with now: none while the local AI or this is
/// off.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn wanted(pool: &SqlitePool) -> sqlx::Result<Option<Model>> {
    if !crate::local_ai::on(pool).await? {
        return Ok(None);
    }
    let chosen = crate::settings::value(pool, READ_ALONG_SETTING).await?;
    Ok(crate::local_ai::subtitles::chosen_model(chosen.as_deref()))
}

/// Hears every audiobook due and matches each to its ebooks, with the model chosen, made by
/// `load` (given it and the thread count) only when there's something to hear. Stops when this
/// is turned off or another model chosen. How many pairs were matched.
///
/// # Errors
///
/// When the database can't be read or written, or the model can't be made.
pub async fn make_all<L, M, B>(
    pool: &SqlitePool,
    ffmpeg: &Path,
    load: M,
    busy: B,
) -> anyhow::Result<usize>
where
    L: Listener,
    M: FnOnce(Model, usize) -> anyhow::Result<Arc<L>> + Send + 'static,
    B: Fn() -> bool,
{
    let Some(model) = wanted(pool).await? else {
        return Ok(0);
    };
    // An ebook that came after its audiobook was heard needs no model.
    let mut made = match_due(pool).await?;
    if hearing::due(pool, model.id).await?.is_empty() {
        return Ok(made);
    }
    let threads = crate::local_ai::threads(pool).await?;
    let listener = tokio::task::spawn_blocking(move || load(model, threads)).await??;
    let still = || async { wanted(pool).await.ok().flatten().map(|m| m.id) == Some(model.id) };
    // Asked again after each: someone may have started another meanwhile.
    while let Some(book) = hearing::due(pool, model.id).await?.into_iter().next() {
        let book = (&book, model.id);
        match hearing::hear(pool, &listener, ffmpeg, book, &busy, &still).await? {
            Outcome::Heard => made += match_due(pool).await?,
            Outcome::Failed(why) => {
                tracing::warn!(
                    edition = book.0.id,
                    error = why,
                    "an audiobook couldn't be heard"
                );
            }
            Outcome::Stopped => break,
        }
    }
    Ok(made)
}

/// An ebook and an audiobook of the same work, heard to the end.
#[derive(Debug, sqlx::FromRow)]
struct Pair {
    ebook: i64,
    audiobook: i64,
    size: i64,
    modified_at: i64,
    root: String,
    rel_path: String,
    heard_at: i64,
}

/// Matches every pair that isn't as both are now: how many.
async fn match_due(pool: &SqlitePool) -> anyhow::Result<usize> {
    let pairs: Vec<Pair> = sqlx::query_as(
        "SELECT e.id AS ebook, a.id AS audiobook, e.size, e.modified_at, l.path AS root,
                e.rel_path, h.updated_at AS heard_at
           FROM audiobook_hearing h
           JOIN book_editions a ON a.id = h.edition_id AND a.size = h.size
                AND a.modified_at = h.modified_at
           JOIN book_editions e ON e.work_id = a.work_id AND e.format = 'epub'
           JOIN libraries l ON l.id = e.library_id AND l.kind = 'books'
          WHERE h.state = 'heard' AND e.missing_since IS NULL AND e.drm = 0
            AND e.read_error IS NULL
            AND EXISTS (SELECT 1 FROM book_chapters c WHERE c.edition_id = e.id)
            AND NOT EXISTS (SELECT 1 FROM read_along r
                             WHERE r.ebook_id = e.id AND r.audiobook_id = a.id
                               AND r.ebook_size = e.size AND r.ebook_modified_at = e.modified_at
                               AND r.heard_at = h.updated_at)",
    )
    .fetch_all(pool)
    .await?;
    let mut made = 0;
    for pair in pairs {
        match match_pair(pool, &pair).await {
            Ok(()) => made += 1,
            // The book can't be read now; it's looked at again next time.
            Err(err) => tracing::warn!(
                edition = pair.ebook,
                error = format!("{err:#}"),
                "an ebook couldn't be matched to its audiobook"
            ),
        }
    }
    Ok(made)
}

/// A sentence of the book: its chapter, its block there, and its characters in the block.
struct Sentence {
    chapter: i64,
    block: usize,
    characters: std::ops::Range<usize>,
    text: String,
}

/// Finds when each sentence of a pair's ebook is read in its audiobook, and keeps it.
async fn match_pair(pool: &SqlitePool, pair: &Pair) -> anyhow::Result<()> {
    let chapters: Vec<(i64, String)> = sqlx::query_as(
        "SELECT number, parts FROM book_chapters WHERE edition_id = ? ORDER BY number",
    )
    .bind(pair.ebook)
    .fetch_all(pool)
    .await?;
    let chapters = chapters
        .into_iter()
        .map(|(number, parts)| Ok((number, serde_json::from_str(&parts)?)))
        .collect::<Result<Vec<(i64, Vec<String>)>, serde_json::Error>>()?;
    // A file that doesn't say how long it is has a guess: what was heard may go on past it.
    let lengths: Vec<f64> = sqlx::query_scalar(
        "SELECT max(p.duration_seconds, coalesce((SELECT max(l.end_seconds)
                    FROM audiobook_lines l
                   WHERE l.edition_id = p.edition_id AND l.part = p.number), 0.0))
           FROM book_audio_parts p WHERE p.edition_id = ? ORDER BY p.number",
    )
    .bind(pair.audiobook)
    .fetch_all(pool)
    .await?;
    let heard: Vec<(i64, f64, f64, Option<String>)> = sqlx::query_as(
        "SELECT part, start_seconds, end_seconds, text FROM audiobook_lines
         WHERE edition_id = ? ORDER BY part, start_seconds",
    )
    .bind(pair.audiobook)
    .fetch_all(pool)
    .await?;
    let (root, path) = (
        PathBuf::from(&pair.root),
        Path::new(&pair.root).join(&pair.rel_path),
    );
    let matched = crate::library::health::within(&root, READING, move || {
        let book = read(&path, &chapters)?;
        anyhow::Ok((follow(&book, &heard, &lengths), book.len()))
    })
    .await
    .map_err(|down| anyhow::anyhow!("the library isn't responding: {}", down.why))??;
    keep(pool, pair, matched).await
}

/// Every sentence of the book at `path`, whose `chapters` are each a number and its documents.
fn read(path: &Path, chapters: &[(i64, Vec<String>)]) -> anyhow::Result<Vec<Sentence>> {
    let (mut archive, layout) = contents::open(path)?;
    let mut out = Vec::new();
    for (chapter, parts) in chapters {
        let (blocks, _) = shown::chapter(&mut archive, &layout, parts)?;
        for (block, shown) in blocks.into_iter().enumerate() {
            let (Shown::Heading(text) | Shown::Paragraph(text)) = shown else {
                continue;
            };
            let characters: Vec<char> = text.chars().collect();
            out.extend(sentences(&text).into_iter().map(|range| Sentence {
                chapter: *chapter,
                block,
                text: characters[range.clone()].iter().collect(),
                characters: range,
            }));
        }
    }
    Ok(out)
}

/// A sentence as kept: its block, its first and last characters, the part it's read in and
/// from when to when there.
type Kept = (usize, usize, usize, usize, f64, f64);

/// The sentences of `book` read aloud, by chapter, in a recording whose parts are `lengths`
/// long and in which `heard` was heard (each line its part, start, end and text, or none for a
/// pause).
fn follow(
    book: &[Sentence],
    heard: &[(i64, f64, f64, Option<String>)],
    lengths: &[f64],
) -> BTreeMap<i64, Vec<Kept>> {
    // Where each part starts in the whole recording.
    let starts: Vec<f64> = lengths
        .iter()
        .scan(0.0, |at, length| {
            let start = *at;
            *at += length;
            Some(start)
        })
        .collect();
    let (mut lines, mut pauses) = (Vec::new(), Vec::new());
    for (part, start, end, text) in heard {
        let Some((from, length)) = usize::try_from(*part)
            .ok()
            .and_then(|p| Some((starts.get(p)?, lengths.get(p)?)))
        else {
            continue;
        };
        let (start, end) = (from + start.min(*length), from + end.min(*length));
        match text {
            Some(text) => lines.push(Line {
                start,
                end,
                text: text.clone(),
            }),
            None => pauses.push(Time { start, end }),
        }
    }
    let texts: Vec<&str> = book.iter().map(|s| s.text.as_str()).collect();
    let mut chapters: BTreeMap<i64, Vec<Kept>> = BTreeMap::new();
    let Some(times) = times(&texts, &lines, &pauses) else {
        return chapters;
    };
    for (sentence, time) in book.iter().zip(times) {
        let Some(time) = time else { continue };
        let part = starts.partition_point(|&s| s <= time.start).max(1) - 1;
        let end = (time.end - starts[part]).min(lengths[part]);
        let start = (time.start - starts[part]).min(end);
        let hundredths = |seconds: f64| (seconds * 100.0).round() / 100.0;
        chapters.entry(sentence.chapter).or_default().push((
            sentence.block,
            sentence.characters.start,
            sentence.characters.end,
            part,
            hundredths(start),
            hundredths(end),
        ));
    }
    chapters
}

/// Keeps what matching a pair gave, in place of what it gave before.
async fn keep(
    pool: &SqlitePool,
    pair: &Pair,
    (chapters, sentences): (BTreeMap<i64, Vec<Kept>>, usize),
) -> anyhow::Result<()> {
    let timed: usize = chapters.values().map(Vec::len).sum();
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM read_along WHERE ebook_id = ? AND audiobook_id = ?")
        .bind(pair.ebook)
        .bind(pair.audiobook)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO read_along (ebook_id, audiobook_id, ebook_size, ebook_modified_at,
             heard_at, sentences, timed) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(pair.ebook)
    .bind(pair.audiobook)
    .bind(pair.size)
    .bind(pair.modified_at)
    .bind(pair.heard_at)
    .bind(i64::try_from(sentences)?)
    .bind(i64::try_from(timed)?)
    .execute(&mut *tx)
    .await?;
    for (chapter, kept) in chapters {
        sqlx::query(
            "INSERT INTO read_along_chapters (ebook_id, audiobook_id, chapter, sentences)
             VALUES (?, ?, ?, ?)",
        )
        .bind(pair.ebook)
        .bind(pair.audiobook)
        .bind(chapter)
        .bind(serde_json::to_string(&kept)?)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
