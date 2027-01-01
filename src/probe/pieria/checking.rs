//! Comparing Pieria's reading of the films and episodes already here with ffprobe's, in the
//! background while an admin has it on (`MELETE_PIERIA_CHECK`, off by default). Both read the
//! file afresh; nothing read here is kept as the file's probe, so what Melete goes by stays
//! ffprobe's. One file at a time, never while video is converted, once per version of the file
//! and of Pieria. The log says what differs by kind of media and field, with technical values
//! only: never a file's name, a title or a language.

use super::*;
use crate::jobs::pace::Pace;
use std::collections::HashSet;
use std::time::SystemTime;

/// The task's name on the Tasks page.
pub(crate) const TASK: &str = "pieria-check";
/// The setting that turns it on.
pub(crate) const SETTING: &str = "MELETE_PIERIA_CHECK";
/// Where Melete's image has the Pieria it comes with.
const BUNDLED: &str = "/usr/local/bin/pieria";
/// Fields whose text comes from ffprobe's own lists of names, so their values may be logged.
/// Numbers and yes or no always may.
const TECHNICAL: &[&str] = &[
    "container",
    "codec",
    "profile",
    "pixel_format",
    "hdr",
    "fallback",
    "channel_layout",
];
/// Differences written out with both values, for the first file of a kind.
const SHOWN: usize = 6;
/// Kinds of difference listed with their files at the end.
const LISTED: i64 = 30;

/// The Pieria to compare with: the one `MELETE_PIERIA_COMPARE` names, or the image's own.
pub(crate) fn program() -> PathBuf {
    comparison().map_or_else(|| PathBuf::from(BUNDLED), |named| named.to_path_buf())
}

/// What a run compared.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub matched: usize,
    pub differed: usize,
    /// Files Pieria gave no usable answer for.
    pub refused: usize,
    /// Files that couldn't be read now; tried again next run.
    pub later: usize,
}

#[derive(sqlx::FromRow)]
struct File {
    id: i64,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: i64,
}

/// A file's size and when it was last changed.
type Stamp = (u64, SystemTime);

/// What comparing one file came to, as stored.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    outcome: &'static str,
    media: String,
    what: String,
    /// The first differences with both values, for the log alone.
    values: String,
}

/// Compares every present film and episode not compared yet in its current version with this
/// Pieria, while it's on. None when it's off or there was nothing to compare.
pub(crate) async fn run(
    pool: &SqlitePool,
    ffprobe: &Path,
    program: &Path,
) -> anyhow::Result<Option<Report>> {
    if !crate::settings::pieria_check(pool).await? {
        return Ok(None);
    }
    let version = version(program).await?;
    let files = pending(pool, &version).await?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut report = Report::default();
    let mut told = HashSet::new();
    let pace = Pace::start(TASK, "comparing Pieria with ffprobe", files.len());
    for file in files {
        crate::transcode::after_viewers().await;
        // Turned off meanwhile: what was compared stays, and the rest waits.
        if !crate::settings::pieria_check(pool).await? {
            return Ok(Some(report));
        }
        let _item = pace.item();
        let path = Path::new(&file.root).join(&file.rel_path);
        let Some(before) = stamp(&path).await else {
            report.later += 1;
            continue;
        };
        let found = compare_one(ffprobe, program, &path, before).await?;
        // Changed or not answering by now: what was read may not be of this file as it is.
        let (Some(found), true) = (found, stamp(&path).await == Some(before)) else {
            report.later += 1;
            continue;
        };
        match found.outcome {
            "matched" => report.matched += 1,
            "differed" => report.differed += 1,
            "refused" => report.refused += 1,
            _ => {}
        }
        // The first of each kind; the rest are counted at the end.
        if matches!(found.outcome, "differed" | "refused")
            && told.insert((found.media.clone(), found.what.clone()))
        {
            tracing::info!(
                file = file.id,
                media = found.media,
                what = found.what,
                values = found.values,
                "{}",
                if found.outcome == "differed" {
                    "Pieria read a file differently from ffprobe"
                } else {
                    "Pieria couldn't read a file ffprobe reads"
                }
            );
        }
        keep(pool, &file, &version, &found).await?;
    }
    pace.finish();
    say_totals(pool, &version).await?;
    Ok(Some(report))
}

/// What `pieria --version` says, such as "pieria 0.1.0".
async fn version(program: &Path) -> anyhow::Result<String> {
    let run = Command::new(program)
        .arg("--version")
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .context("Pieria didn't say its version in 10 seconds")?
        .with_context(|| format!("starting {}", program.display()))?;
    let said: String = String::from_utf8_lossy(&out.stdout)
        .trim()
        .chars()
        .take(80)
        .collect();
    anyhow::ensure!(
        out.status.success() && said.starts_with("pieria "),
        "{} isn't Pieria",
        program.display()
    );
    Ok(said)
}

/// The present films' and episodes' files not compared in this version with this Pieria.
async fn pending(pool: &SqlitePool, version: &str) -> sqlx::Result<Vec<File>> {
    sqlx::query_as(
        "SELECT f.id, l.path AS root, f.rel_path, f.size, f.modified_at
         FROM media_files f
         JOIN libraries l ON l.id = f.library_id
         LEFT JOIN pieria_checks c ON c.file_id = f.id AND c.size = f.size
             AND c.modified_at = f.modified_at AND c.pieria = ?
         WHERE f.missing_since IS NULL AND c.file_id IS NULL
         ORDER BY f.library_id, f.rel_path",
    )
    .bind(version)
    .fetch_all(pool)
    .await
}

/// The file's size and time as they are now; None when it doesn't open, or its library doesn't
/// answer.
async fn stamp(path: &Path) -> Option<Stamp> {
    use crate::library::health::{LIMIT, within};
    let at = path.to_path_buf();
    let read = move || {
        let now = std::fs::File::open(at)?.metadata()?;
        std::io::Result::Ok((now.len(), now.modified()?))
    };
    within(path, LIMIT, read).await.ok()?.ok()
}

/// Reads one file with both; None when it can't be read now.
async fn compare_one(
    ffprobe: &Path,
    program: &Path,
    path: &Path,
    before: Stamp,
) -> anyhow::Result<Option<Found>> {
    let reference = match crate::probe::chapters::reference(ffprobe, path).await {
        Ok(reference) => reference,
        Err(ProbeError::Failed(_)) => {
            return Ok(Some(Found {
                outcome: "unread",
                media: String::new(),
                what: String::new(),
                values: String::new(),
            }));
        }
        Err(ProbeError::TimedOut | ProbeError::Unreadable(_)) => return Ok(None),
        Err(err @ ProbeError::Unavailable(_)) => bail!("{err}"),
    };
    let media = media(&reference.info);
    let answer = match patient(program, path, before, PROBE_TIMEOUT).await {
        // Pieria leaves a file's overall bit rate to Melete, which works it out from the size.
        Ok(mut other) => {
            if other.info.bit_rate.is_none() {
                other.info.bit_rate = reference.info.bit_rate;
            }
            differences(&reference, &other).map(|fields| (fields, other))
        }
        Err(why) => Err(why),
    };
    Ok(Some(match answer {
        Ok((fields, other)) => Found {
            outcome: if fields.is_empty() {
                "matched"
            } else {
                "differed"
            },
            media,
            what: kinds(&fields),
            values: values(&reference, &other, &fields),
        },
        Err(Failure::Read) => return Ok(None),
        Err(Failure::Unavailable) => bail!("{} can't be started", program.display()),
        Err(why) => Found {
            outcome: "refused",
            media,
            what: format!("{why:?}"),
            values: String::new(),
        },
    }))
}

/// Pieria's answer, asked for twice when the first takes too long: a busy disk isn't Pieria's
/// doing, and what's kept isn't asked again. The wait in between can be long, so the file has to
/// open and be as it was `before`.
async fn patient(
    program: &Path,
    path: &Path,
    before: Stamp,
    budget: Duration,
) -> Result<Probed, Failure> {
    match candidate(program, path, budget).await {
        Err(Failure::TimedOut) => {
            crate::transcode::after_viewers().await;
            if stamp(path).await != Some(before) {
                return Err(Failure::Read);
            }
            candidate(program, path, budget).await
        }
        answer => answer,
    }
}

/// The container and the codecs, each once: "matroska hevc eac3 subrip".
fn media(info: &MediaInfo) -> String {
    let container = info.container.as_deref().unwrap_or("unknown");
    let mut words = vec![container.split(',').next().unwrap_or(container)];
    let video = info.video.iter().map(|v| v.codec.as_str());
    let audio = info.audio.iter().map(|a| a.codec.as_str());
    for codec in video.chain(audio) {
        if !words.contains(&codec) {
            words.push(codec);
        }
    }
    words.join(" ")
}

/// The fields' names without which stream or chapter they're of, each once.
fn kinds(fields: &BTreeSet<String>) -> String {
    let names: BTreeSet<String> = fields
        .iter()
        .map(|field| {
            field
                .split('.')
                .map(|part| part.split('[').next().unwrap_or(part))
                .collect::<Vec<_>>()
                .join(".")
        })
        .collect();
    names.into_iter().collect::<Vec<_>>().join(" ")
}

/// The first differences with ffprobe's value, then Pieria's. Free text is never written out.
fn values(reference: &Probed, other: &Probed, fields: &BTreeSet<String>) -> String {
    let (Ok(theirs), Ok(ours)) = (
        serde_json::to_value((&reference.info, &reference.chapters)),
        serde_json::to_value((&other.info, &other.chapters)),
    ) else {
        return String::new();
    };
    let shown = fields.iter().filter_map(|field| {
        let name = field.rsplit('.').next().unwrap_or(field);
        let (part, rest) = match field.strip_prefix("chapters") {
            Some(rest) => (1, rest),
            None => (0, field.as_str()),
        };
        let pointer = rest
            .split(['.', '[', ']'])
            .filter(|step| !step.is_empty())
            .fold(String::new(), |at, step| format!("{at}/{step}"));
        let value = |of: &Value| {
            let found = of[part].pointer(&pointer)?;
            let plain = found.is_number() || found.is_boolean() || found.is_null();
            (plain || TECHNICAL.contains(&name)).then(|| found.to_string())
        };
        Some(format!("{field} {} / {}", value(&theirs)?, value(&ours)?))
    });
    shown.take(SHOWN).collect::<Vec<_>>().join(", ")
}

async fn keep(pool: &SqlitePool, file: &File, version: &str, found: &Found) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO pieria_checks (file_id, size, modified_at, checked_at, pieria, outcome,
             media, found)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (file_id) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, checked_at = excluded.checked_at,
             pieria = excluded.pieria, outcome = excluded.outcome, media = excluded.media,
             found = excluded.found",
    )
    .bind(file.id)
    .bind(file.size)
    .bind(file.modified_at)
    .bind(unix_now())
    .bind(version)
    .bind(found.outcome)
    .bind(&found.media)
    .bind(&found.what)
    .execute(pool)
    .await?;
    Ok(())
}

/// The files compared with this Pieria (`?1`) that are still here in the version compared.
macro_rules! compared {
    () => {
        "FROM pieria_checks c JOIN media_files f ON f.id = c.file_id AND f.size = c.size
             AND f.modified_at = c.modified_at AND f.missing_since IS NULL
         WHERE c.pieria = ?1"
    };
}

/// Logs what every file here compared with this Pieria came to, whichever run compared it.
async fn say_totals(pool: &SqlitePool, version: &str) -> sqlx::Result<()> {
    let (files, matched, differed, refused) = totals_of(pool, version).await?;
    tracing::info!(
        pieria = version,
        files,
        matched,
        differed,
        refused,
        "Pieria compared with ffprobe on the films and episodes here"
    );
    let kinds: Vec<(String, String, String, i64)> = sqlx::query_as(concat!(
        "SELECT c.outcome, c.media, c.found, count(*) AS files ",
        compared!(),
        " AND c.outcome IN ('differed', 'refused')
         GROUP BY c.outcome, c.media, c.found
         ORDER BY files DESC, c.outcome, c.media, c.found LIMIT ?2"
    ))
    .bind(version)
    .bind(LISTED)
    .fetch_all(pool)
    .await?;
    for (outcome, media, what, files) in kinds {
        tracing::info!(files, outcome, media, what, "Pieria and ffprobe disagree");
    }
    Ok(())
}

/// How many files were compared, and how many matched, differed and were refused.
async fn totals_of(pool: &SqlitePool, version: &str) -> sqlx::Result<(i64, i64, i64, i64)> {
    sqlx::query_as(concat!(
        "SELECT count(*), coalesce(sum(c.outcome = 'matched'), 0),
             coalesce(sum(c.outcome = 'differed'), 0), coalesce(sum(c.outcome = 'refused'), 0) ",
        compared!(),
        " AND c.outcome <> 'unread'"
    ))
    .bind(version)
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests;
