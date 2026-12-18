//! Subtitles translated on the server, only when someone asks: a text subtitle of a video, in a
//! language one of the catalogue's translation models reads, into the language it writes, line
//! by line. Kept as WebVTT in the data folder (`subtitles/machine/`), never in the library, and
//! listed with the video's other subtitles as machine-made.
//!
//! Off by default (`MELETE_LOCAL_AI_TRANSLATION`), and only with the local AI on. A request
//! keeps the subtitle to translate beside where the translation will go and wakes the
//! background task ([`translate_all`]), which translates one subtitle at a time on the local
//! AI's cores, never while a video is transcoded.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;

use super::catalogue::{Model, TRANSLATORS};

#[cfg(feature = "local-ai")]
pub mod model;
pub mod standing;

#[cfg(test)]
mod tests;

/// Whether subtitles are translated when someone asks (`MELETE_LOCAL_AI_TRANSLATION`).
pub const TRANSLATION_SETTING: &str = "MELETE_LOCAL_AI_TRANSLATION";

/// How many lines are translated between looks at whether a video is being transcoded.
const BATCH: usize = 25;

/// How long to wait while a video is transcoded before looking again.
const WAIT: Duration = Duration::from_secs(30);

/// What translates a line: a model ([`model::OpusModel`]), or a stand-in in tests. Blocks:
/// run it off the async threads.
pub trait Translates: Send + Sync + 'static {
    /// `text` in the language the model writes.
    ///
    /// # Errors
    ///
    /// When the model fails.
    fn line(&self, text: &str) -> anyhow::Result<String>;
}

/// Whether an admin turned translation on, with the local AI.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    Ok(super::on(pool).await?
        && crate::settings::value(pool, TRANSLATION_SETTING)
            .await?
            .as_deref()
            == Some("on"))
}

/// The model that translates `from` into `into` (two-letter codes), if the catalogue has one.
pub fn translator(from: &str, into: &str) -> Option<&'static Model> {
    let id = format!("translation-{from}-{into}-1");
    TRANSLATORS.iter().find(|model| model.id == id)
}

/// The languages something in `from` can be translated into.
pub fn into_from(from: &str) -> Vec<&'static str> {
    TRANSLATORS
        .iter()
        .filter_map(|model| {
            let pair = model.id.strip_prefix("translation-")?.strip_suffix("-1")?;
            let (source, target) = pair.split_once('-')?;
            (source == from).then_some(target)
        })
        .collect()
}

/// A file's version: its id, size and time.
pub type Version = (i64, i64, i64);

/// Where the translation of a version of a file into `language` is kept, under the data
/// folder's `subtitles` folder.
pub fn path(subtitles: &Path, version: Version, language: &str) -> PathBuf {
    let (id, size, modified) = version;
    subtitles
        .join("machine")
        .join(format!("{id}-{size}-{modified}.{language}.vtt"))
}

/// Where the subtitle being translated waits until it's done.
fn source_path(subtitles: &Path, version: Version, language: &str) -> PathBuf {
    path(subtitles, version, language).with_extension("source.vtt")
}

/// Where a translation stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Waiting for the background task, or being translated.
    Waiting,
    /// Done, and listed with the video's subtitles.
    Made,
    /// The last try failed (why), and it's tried again.
    Failed(String),
}

/// What's asked: a version of a file, the subtitle to translate (its id in the subtitle list
/// and its language) and the language wanted.
pub struct Ask<'a> {
    /// The file as it is now.
    pub version: Version,
    /// The subtitle's id in the subtitle list.
    pub track: &'a str,
    /// The subtitle's language, two letters.
    pub from: &'a str,
    /// The language wanted, two letters.
    pub into: &'a str,
    /// The subtitle, as WebVTT.
    pub vtt: &'a str,
}

/// Asks for a translation: kept for the background task, unless one into that language was
/// made for the file as it is or is waiting. Where it stands: one that failed is tried again,
/// and why the last try failed is given back.
///
/// # Errors
///
/// When the database or the subtitle's file can't be written.
pub async fn ask(pool: &SqlitePool, subtitles: &Path, ask: &Ask<'_>) -> anyhow::Result<Standing> {
    let (id, size, modified) = ask.version;
    let known: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT state, error FROM machine_translations
          WHERE file_id = ? AND size = ? AND modified_at = ? AND language = ?",
    )
    .bind(id)
    .bind(size)
    .bind(modified)
    .bind(ask.into)
    .fetch_optional(pool)
    .await?;
    let mut failed = None;
    match known {
        Some((state, _)) if state == "waiting" => return Ok(Standing::Waiting),
        Some((state, _))
            if state == "made"
                && tokio::fs::try_exists(path(subtitles, ask.version, ask.into)).await? =>
        {
            return Ok(Standing::Made);
        }
        Some((state, error)) if state == "failed" => failed = error,
        _ => {}
    }
    let model = translator(ask.from, ask.into)
        .ok_or_else(|| anyhow::anyhow!("no model translates {} into {}", ask.from, ask.into))?;
    write(&source_path(subtitles, ask.version, ask.into), ask.vtt).await?;
    sqlx::query(
        "INSERT INTO machine_translations
             (file_id, size, modified_at, language, source_track, source_language, model,
              state, cues, error, asked_at, made_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, 'waiting', 0, NULL, ?, NULL)
         ON CONFLICT (file_id, size, modified_at, language) DO UPDATE SET
             source_track = excluded.source_track, source_language = excluded.source_language,
             model = excluded.model, state = 'waiting', cues = 0, error = NULL,
             asked_at = excluded.asked_at, made_at = NULL, lines_done = NULL,
             lines_total = NULL",
    )
    .bind(id)
    .bind(size)
    .bind(modified)
    .bind(ask.into)
    .bind(ask.track)
    .bind(ask.from)
    .bind(model.id)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(failed.map_or(Standing::Waiting, Standing::Failed))
}

/// The translations made for a version of a file, by language, with the language each was
/// translated from.
///
/// # Errors
///
/// When the database can't be read.
pub async fn made_for(pool: &SqlitePool, version: Version) -> sqlx::Result<Vec<(String, String)>> {
    let (id, size, modified) = version;
    sqlx::query_as(
        "SELECT language, source_language FROM machine_translations
          WHERE file_id = ? AND size = ? AND modified_at = ? AND state = 'made'
          ORDER BY language",
    )
    .bind(id)
    .bind(size)
    .bind(modified)
    .fetch_all(pool)
    .await
}

/// One line of a WebVTT file: its timing line, as written, and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// "00:00:01.000 --> 00:00:02.500", with any settings after it.
    pub timing: String,
    /// Its text, its lines joined by spaces and its tags left out.
    pub text: String,
}

/// The lines of a WebVTT file, in order: its header, notes, styles and regions left out.
pub fn lines_of(vtt: &str) -> Vec<Line> {
    let vtt = vtt.replace("\r\n", "\n");
    vtt.split("\n\n")
        .filter_map(|block| {
            let mut rows = block.lines().skip_while(|row| !row.contains("-->"));
            let timing = rows.next()?.trim().to_owned();
            let text = rows
                .map(|row| untagged(row.trim()))
                .filter(|row| !row.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!text.is_empty()).then_some(Line { timing, text })
        })
        .collect()
}

/// `row` without WebVTT's tags (`<i>`, `<c.yellow>`, `<00:01.000>`) and with its entities read.
fn untagged(row: &str) -> String {
    let mut out = String::with_capacity(row.len());
    let mut in_tag = false;
    for c in row.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// `lines` as a WebVTT file, with a note saying what they were translated from and by which
/// model.
pub fn webvtt(lines: &[Line], from: &str, model: &str) -> String {
    let mut out = format!("WEBVTT\n\nNOTE Translated from {from} by {model} on this server\n\n");
    for line in lines {
        let text = line
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        out.push_str(&format!("{}\n{text}\n\n", line.timing));
    }
    out
}

/// A translation waiting for the background task.
struct Waiting {
    version: Version,
    language: String,
    from: String,
    model: String,
}

/// Forgets translations of files that are gone or have changed since, and removes their
/// files: how many.
///
/// # Errors
///
/// When the database can't be read or written, or a file can't be removed.
pub async fn forget_outdated(pool: &SqlitePool, subtitles: &Path) -> anyhow::Result<usize> {
    let outdated: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "SELECT t.file_id, t.size, t.modified_at, t.language FROM machine_translations t
           LEFT JOIN media_files f ON f.id = t.file_id
          WHERE f.id IS NULL OR f.missing_since IS NOT NULL
             OR f.size <> t.size OR f.modified_at <> t.modified_at",
    )
    .fetch_all(pool)
    .await?;
    for (id, size, modified, language) in &outdated {
        let version = (*id, *size, *modified);
        remove(&path(subtitles, version, language)).await?;
        remove(&source_path(subtitles, version, language)).await?;
        sqlx::query(
            "DELETE FROM machine_translations
              WHERE file_id = ? AND size = ? AND modified_at = ? AND language = ?",
        )
        .bind(id)
        .bind(size)
        .bind(modified)
        .bind(language)
        .execute(pool)
        .await?;
    }
    Ok(outdated.len())
}

/// Translates every subtitle waiting, oldest first, each with its pair's model, made by `load`
/// (given it and the thread count) once for the subtitles it translates. Waits while `busy`
/// says a video is transcoded, and stops when translation or the local AI is turned off. How
/// many were translated.
///
/// # Errors
///
/// When the database can't be read or written, or a file can't be.
pub async fn translate_all<T, F, B>(
    pool: &SqlitePool,
    subtitles: &Path,
    load: F,
    busy: B,
) -> anyhow::Result<usize>
where
    T: Translates,
    F: Fn(Model, usize) -> anyhow::Result<T> + Clone + Send + 'static,
    B: Fn() -> bool,
{
    forget_outdated(pool, subtitles).await?;
    if !on(pool).await? {
        return Ok(0);
    }
    let rows: Vec<(i64, i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT file_id, size, modified_at, language, source_language, model
           FROM machine_translations WHERE state = 'waiting' ORDER BY model, asked_at",
    )
    .fetch_all(pool)
    .await?;
    let waiting: Vec<Waiting> = rows
        .into_iter()
        .map(|(id, size, modified, language, from, model)| Waiting {
            version: (id, size, modified),
            language,
            from,
            model,
        })
        .collect();
    let threads = super::threads(pool).await?;
    let mut loaded: Option<(String, Result<Arc<T>, String>)> = None;
    let mut made = 0;
    for job in waiting {
        if loaded.as_ref().is_none_or(|(id, _)| *id != job.model) {
            // One model in memory at a time: the last one goes before the next is loaded.
            drop(loaded.take());
            let model = TRANSLATORS.iter().find(|m| m.id == job.model).copied();
            let load = load.clone();
            let translator = match model {
                Some(model) => tokio::task::spawn_blocking(move || load(model, threads))
                    .await?
                    .map(Arc::new)
                    .map_err(|err| format!("{err:#}")),
                None => Err(format!("this version has no model {}", job.model)),
            };
            loaded = Some((job.model.clone(), translator));
        }
        let Some((_, translator)) = &loaded else {
            continue;
        };
        let outcome = match translator {
            Ok(translator) => match translate(pool, subtitles, translator, &job, &busy).await? {
                Some(outcome) => outcome,
                // Turned off meanwhile: left waiting for when it's on again.
                None => break,
            },
            Err(why) => Err(why.clone()),
        };
        made += usize::from(outcome.is_ok());
        finish(pool, subtitles, &job, outcome).await?;
    }
    Ok(made)
}

/// Translates one subtitle's lines into its file: how many lines were written, or why it
/// couldn't be done; none when translation was turned off meanwhile.
async fn translate<T: Translates, B: Fn() -> bool>(
    pool: &SqlitePool,
    subtitles: &Path,
    translator: &Arc<T>,
    job: &Waiting,
    busy: &B,
) -> anyhow::Result<Option<Result<usize, String>>> {
    let source = source_path(subtitles, job.version, &job.language);
    let vtt = match tokio::fs::read_to_string(&source).await {
        Ok(vtt) => vtt,
        Err(err) => {
            return Ok(Some(Err(format!(
                "the subtitle to translate is gone: {err}"
            ))));
        }
    };
    let lines = lines_of(&vtt);
    let mut done = Vec::with_capacity(lines.len());
    let mut read = 0;
    standing::progress(pool, job.version, &job.language, (read, lines.len())).await?;
    for batch in lines.chunks(BATCH) {
        while busy() {
            tokio::time::sleep(WAIT).await;
        }
        if !on(pool).await? {
            return Ok(None);
        }
        read += batch.len();
        let (translator, batch) = (translator.clone(), batch.to_vec());
        let translated = tokio::task::spawn_blocking(move || {
            batch
                .into_iter()
                .map(|line| {
                    let text = translator.line(&line.text)?;
                    Ok(Line {
                        timing: line.timing,
                        text: text.trim().to_owned(),
                    })
                })
                .collect::<anyhow::Result<Vec<Line>>>()
        })
        .await?;
        match translated {
            Ok(lines) => done.extend(lines.into_iter().filter(|l| !l.text.is_empty())),
            Err(err) => return Ok(Some(Err(format!("the model failed: {err:#}")))),
        }
        standing::progress(pool, job.version, &job.language, (read, lines.len())).await?;
    }
    if done.is_empty() {
        return Ok(Some(Err(
            "the subtitle has no lines to translate".to_owned()
        )));
    }
    let text = webvtt(&done, &job.from, &job.model);
    write(&path(subtitles, job.version, &job.language), &text).await?;
    Ok(Some(Ok(done.len())))
}

/// Keeps what came of a translation, and removes the subtitle it was made from.
async fn finish(
    pool: &SqlitePool,
    subtitles: &Path,
    job: &Waiting,
    outcome: Result<usize, String>,
) -> anyhow::Result<()> {
    let (id, size, modified) = job.version;
    let (state, cues, error) = match &outcome {
        Ok(cues) => ("made", *cues, None),
        Err(why) => {
            tracing::warn!(file = id, error = why, "a subtitle couldn't be translated");
            ("failed", 0, Some(why.as_str()))
        }
    };
    sqlx::query(
        "UPDATE machine_translations SET state = ?, cues = ?, error = ?, made_at = ?
          WHERE file_id = ? AND size = ? AND modified_at = ? AND language = ?",
    )
    .bind(state)
    .bind(i64::try_from(cues).unwrap_or(i64::MAX))
    .bind(error)
    .bind(crate::db::unix_now())
    .bind(id)
    .bind(size)
    .bind(modified)
    .bind(&job.language)
    .execute(pool)
    .await?;
    remove(&source_path(subtitles, job.version, &job.language)).await?;
    Ok(())
}

/// Writes `text` to `file` whole: to a file beside it first, then moved into place.
async fn write(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        tokio::fs::create_dir_all(folder).await?;
    }
    let part = file.with_extension("part");
    tokio::fs::write(&part, text).await?;
    tokio::fs::rename(&part, file).await
}

async fn remove(file: &Path) -> std::io::Result<()> {
    match tokio::fs::remove_file(file).await {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}
