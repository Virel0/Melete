//! Recaps at the start of episodes, so apps can offer to skip them.
//!
//! A chapter named as a recap ([`crate::probe::is_recap`]) is the recap, as the file's author
//! marked it, and nothing more is looked for in that file. Otherwise a recap is clips of
//! earlier episodes, so it shares audio with them where the rest of the season doesn't (which
//! is how it differs from an intro). Only the stretch before the intro and a short one right
//! after it are fingerprinted (without an intro, the first few minutes), and compared with the
//! whole of the two episodes before it in the order the series follows (by season, then
//! episode), less their intros and all from their credits on, where a preview of this episode
//! would be. Each stretch of at least [`CLIP_SHORTEST`] seconds shared with one of them is a
//! clip; clips close together on one side of the intro are the recap when, together, they're
//! of a plausible length ([`RECAP_LENGTH`]). A recap never overlaps the intro.
//!
//! Looked for after intros and credits while those are (`MELETE_INTRO_DETECTION`), as it
//! decodes the whole of earlier episodes: each version of a file once, and again when its
//! intro changes or the way it's done does ([`DETECTION`]). An episode with no earlier one in
//! the library waits for one.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::Path;

use sqlx::SqlitePool;

use super::fingerprint::{self, frames, seconds, shared};
use super::{Segment, audio, length, round, unix_now};
use crate::probe::{chapters_of, named_recap_and_preview, named_segments};

/// The way recaps are found, kept with each look: a file looked at an older way is looked at
/// again.
pub const DETECTION: i64 = 1;
/// How much after the intro is looked at.
const AFTER_INTRO: f64 = 150.0;
/// Without an intro, how much of the start is looked at: these few minutes, a third of the
/// episode at most.
const NO_INTRO: f64 = 300.0;
/// The shortest clip of an earlier episode counted.
const CLIP_SHORTEST: f64 = 4.0;
/// The most seconds between two clips of one recap; and after an intro, the most before its
/// first clip.
const CLOSE: f64 = 20.0;
/// A recap's edge this close to its stretch's (the file's start, the intro) goes to it.
const SNAP: f64 = 3.0;
/// Shortest and longest plausible recaps, in seconds.
const RECAP_LENGTH: (f64, f64) = (15.0, 300.0);
/// Earlier episodes each one is compared with.
const EARLIER: usize = 2;
/// The stretch is compared a piece at a time, pieces this long, each overlapping the next by
/// half: a short clip stands out better against a short piece than a long one.
const PIECE: f64 = 30.0;
/// The most clips taken from one piece.
const MOST_CLIPS: usize = 16;

/// What a pass of recap detection did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Episodes looked at, failures included.
    pub scanned: usize,
    /// Recaps found by listening.
    pub recaps: usize,
    /// Of those looked at, episodes whose audio couldn't be decoded.
    pub failed: usize,
}

/// What each pass of segment detection did: matching episodes, credits alone, recaps.
pub type Passes = (super::Report, super::ending::Found, Found);

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: i64,
    series_id: i64,
    season: i64,
    episode: i64,
    duration: f64,
    /// Its intro has been looked for in this version, and its recap not yet (or not since).
    pending: bool,
}

/// A recap of a file as it is now, found by listening: `None` when none was, or the file
/// changed since.
pub async fn of_file(pool: &SqlitePool, file_id: i64) -> sqlx::Result<Option<Segment>> {
    let found: Option<(f64, f64)> = sqlx::query_as(
        "SELECT m.start_seconds, m.end_seconds FROM media_segments m
         JOIN media_recap_scans r ON r.file_id = m.file_id
         JOIN media_files f ON f.id = m.file_id
             AND f.size = r.size AND f.modified_at = r.modified_at
         WHERE m.file_id = ? AND m.kind = 'recap'",
    )
    .bind(file_id)
    .fetch_optional(pool)
    .await?;
    Ok(found.map(|(start, end)| Segment { start, end }))
}

/// `recap` with any part of it that overlaps `intro` taken off: what's before the intro when
/// it starts before it, else what's after it; `None` when less than a second is left.
pub fn apart(recap: Segment, intro: Option<Segment>) -> Option<Segment> {
    let kept = match intro {
        Some(intro) if recap.start < intro.end && intro.start < recap.end => {
            if recap.start < intro.start {
                Segment {
                    start: recap.start,
                    end: intro.start,
                }
            } else {
                Segment {
                    start: intro.end,
                    end: recap.end,
                }
            }
        }
        _ => recap,
    };
    (length(kept) >= 1.0).then_some(kept)
}

/// What follows matching intros and credits (`matched`): credits in files alone, as
/// [`super::ending::find_pending`] looks for them, then recaps.
pub async fn after(
    pool: &SqlitePool,
    ffmpeg: &Path,
    matched: super::Report,
) -> anyhow::Result<Passes> {
    let alone = super::ending::find_pending(pool, ffmpeg).await?;
    Ok((matched, alone, find_pending(pool, ffmpeg).await?))
}

/// Looks for a recap in every episode whose intro has been looked for and whose recap hasn't,
/// in its current version.
pub async fn find_pending(pool: &SqlitePool, ffmpeg: &Path) -> anyhow::Result<Found> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT f.id, l.path AS root, f.rel_path, f.size, f.modified_at, f.series_id, f.season,
             f.episode, json_extract(p.info, '$.duration_seconds') AS duration,
             (EXISTS (SELECT 1 FROM media_segment_scans s WHERE s.file_id = f.id
                  AND s.size = f.size AND s.modified_at = f.modified_at)
              AND NOT EXISTS (SELECT 1 FROM media_recap_scans r WHERE r.file_id = f.id
                  AND r.size = f.size AND r.modified_at = f.modified_at AND r.version = ?1
                  AND r.intro_end IS (SELECT m.end_seconds FROM media_segments m
                      WHERE m.file_id = f.id AND m.kind = 'intro'))) AS pending
         FROM media_files f
         JOIN libraries l ON l.id = f.library_id
         JOIN media_probes p ON p.file_id = f.id AND p.size = f.size
             AND p.modified_at = f.modified_at
         WHERE f.missing_since IS NULL AND f.series_id IS NOT NULL AND f.season > 0
           AND json_extract(p.info, '$.duration_seconds') >= ?2
         ORDER BY f.series_id, f.season, f.episode, f.id",
    )
    .bind(DETECTION)
    .bind(super::SHORTEST)
    .fetch_all(pool)
    .await?;
    // Each pending episode with the episodes before it, nearest first, one file each.
    let mut work: Vec<(&Row, Vec<&Row>)> = Vec::new();
    for (n, row) in rows.iter().enumerate().filter(|(_, r)| r.pending) {
        let mut earlier: Vec<&Row> = Vec::new();
        for other in rows[..n].iter().rev() {
            let before = (other.season, other.episode) < (row.season, row.episode);
            if other.series_id != row.series_id || earlier.len() == EARLIER {
                break;
            }
            let new = earlier
                .last()
                .is_none_or(|e| (e.season, e.episode) != (other.season, other.episode));
            if before && new {
                earlier.push(other);
            }
        }
        // One file of each episode: the first, as rows are in order.
        for e in &mut earlier {
            let first = rows
                .iter()
                .find(|r| (r.series_id, r.season, r.episode) == (e.series_id, e.season, e.episode));
            *e = first.unwrap_or(e);
        }
        if !earlier.is_empty() {
            work.push((row, earlier));
        }
    }
    let pace = crate::jobs::pace::Pace::start("segments", "looking for recaps", work.len());
    let mut found = Found::default();
    let mut prints: HashMap<i64, Option<Vec<u32>>> = HashMap::new();
    for (row, earlier) in work {
        crate::transcode::after_viewers().await;
        let item = pace.item();
        prints.retain(|id, _| earlier.iter().any(|e| e.id == *id) || *id == row.id);
        let Some(outcome) = look_at(pool, ffmpeg, row, &earlier, &mut prints).await? else {
            continue;
        };
        found.scanned += 1;
        match &outcome {
            Err(why) => {
                tracing::warn!(
                    rel_path = row.rel_path,
                    why,
                    "couldn't read an episode's audio"
                );
                found.failed += 1;
                item.failed();
            }
            Ok(recap) => found.recaps += usize::from(recap.is_some()),
        }
        record(pool, row, outcome).await?;
    }
    pace.finish();
    Ok(found)
}

/// Whether a file opens now; when it doesn't, its drive dropped out, which says nothing about it.
async fn opens(path: &Path) -> bool {
    crate::library::health::opens(path).await.is_ok()
}

/// The recap found in `row`, or why its audio couldn't be read; `None` when it ran out of time
/// or its drive dropped out, and is tried again next pass.
async fn look_at(
    pool: &SqlitePool,
    ffmpeg: &Path,
    row: &Row,
    earlier: &[&Row],
    prints: &mut HashMap<i64, Option<Vec<u32>>>,
) -> anyhow::Result<Option<Result<Option<Segment>, String>>> {
    let chapters = chapters_of(pool, row.id).await?;
    if named_recap_and_preview(&chapters).0.is_some() {
        // Marked by the file's author: served from the chapter, nothing to look for.
        return Ok(Some(Ok(None)));
    }
    let named = named_segments(&chapters).0.map(|c| Segment {
        start: c.start,
        end: c.end,
    });
    let intro = named.or(super::sourced(pool, row.id)
        .await?
        .and_then(|found| found.0));
    let path = Path::new(&row.root).join(&row.rel_path);
    for e in earlier {
        if let Entry::Vacant(entry) = prints.entry(e.id) {
            let Some(print) = whole(pool, ffmpeg, e).await? else {
                return Ok(None);
            };
            if print.is_none() && !opens(&path).await {
                return Ok(None);
            }
            entry.insert(print);
        }
    }
    let theirs: Vec<&Vec<u32>> = earlier
        .iter()
        .filter_map(|e| prints[&e.id].as_ref())
        .collect();
    let mut best: Option<(Segment, f64)> = None;
    for (stretch, after_intro) in stretches(intro, row.duration) {
        let print = match audio(ffmpeg, &path, stretch.start, length(stretch)).await {
            Ok(Some(samples)) => fingerprint::fingerprint(&samples),
            Ok(None) => return Ok(None),
            Err(_) if !opens(&path).await => return Ok(None),
            Err(why) => return Ok(Some(Err(why))),
        };
        let mut found = clips(&print, stretch.start, &theirs);
        if let Some((recap, matched)) = recap_in(&mut found, stretch, after_intro)
            && best.is_none_or(|(_, most)| matched > most)
        {
            best = Some((recap, matched));
        }
    }
    Ok(Some(Ok(best.map(|(recap, _)| recap))))
}

/// The whole of an earlier episode, fingerprinted, with its intro and all from its credits on
/// left out (as [`u32::MAX`], which nothing matches, as nor does silence); `None` inside when it
/// can't be read, `None` outside when it ran out of time.
async fn whole(
    pool: &SqlitePool,
    ffmpeg: &Path,
    row: &Row,
) -> anyhow::Result<Option<Option<Vec<u32>>>> {
    let path = Path::new(&row.root).join(&row.rel_path);
    let mut print = match audio(ffmpeg, &path, 0.0, row.duration).await {
        Ok(Some(samples)) => fingerprint::fingerprint(&samples),
        Ok(None) => return Ok(None),
        Err(_) => return Ok(Some(None)),
    };
    for hash in &mut print {
        if *hash == 0 {
            *hash = u32::MAX;
        }
    }
    let (intro, credits) = super::sourced(pool, row.id).await?.unwrap_or((None, None));
    let chapters = chapters_of(pool, row.id).await?;
    let (intro_chapter, credits_chapter) = named_segments(&chapters);
    let as_segment = |c: &crate::probe::Chapter| Segment {
        start: c.start,
        end: c.end,
    };
    let mut left_out: Vec<Segment> = [intro, intro_chapter.map(as_segment)]
        .into_iter()
        .flatten()
        .collect();
    let credits_from = [credits.map(|(c, _)| c), credits_chapter.map(as_segment)]
        .into_iter()
        .flatten()
        .map(|c| c.start)
        .reduce(f64::min);
    if let Some(start) = credits_from {
        left_out.push(Segment {
            start,
            end: row.duration,
        });
    }
    let total = print.len();
    let at = |s: f64| frames(s.max(0.0)).min(total);
    for part in left_out {
        let start = at(part.start);
        print[start..at(part.end).max(start)].fill(u32::MAX);
    }
    Ok(Some(Some(print)))
}

/// Where a recap is looked for: before the intro, and a short stretch after it (`true`), or
/// without one the start of the episode.
fn stretches(intro: Option<Segment>, duration: f64) -> Vec<(Segment, bool)> {
    let Some(intro) = intro else {
        let end = NO_INTRO.min(duration / 3.0);
        return vec![(Segment { start: 0.0, end }, false)];
    };
    let before = Segment {
        start: 0.0,
        end: intro.start,
    };
    let after = Segment {
        start: intro.end,
        end: (intro.end + AFTER_INTRO).min(duration),
    };
    [(before, false), (after, true)]
        .into_iter()
        .filter(|(s, _)| length(*s) >= RECAP_LENGTH.0)
        .collect()
}

/// The clips `print` (audio from `from` seconds) shares with the earlier episodes', in its own
/// seconds, a piece at a time: those of overlapping pieces may overlap. Each clip found is left
/// out of the rest of its piece (as 0, which nothing in an earlier episode's print is).
fn clips(print: &[u32], from: f64, earlier: &[&Vec<u32>]) -> Vec<Segment> {
    let (piece, step) = (frames(PIECE), frames(PIECE / 2.0));
    let mut found = Vec::new();
    for theirs in earlier {
        let mut start = 0;
        while start < print.len() {
            let end = (start + piece).min(print.len());
            let mut mine = print[start..end].to_vec();
            for _ in 0..MOST_CLIPS {
                let Some(clip) = shared(&mine, theirs, frames(CLIP_SHORTEST)) else {
                    break;
                };
                mine[clip.a.0..clip.a.1].fill(0);
                let (a, b) = (start + clip.a.0, start + clip.a.1);
                found.push(Segment {
                    start: round(from + seconds(a)),
                    end: round(from + seconds(b)),
                });
            }
            if end == print.len() {
                break;
            }
            start += step;
        }
    }
    found
}

/// The recap made of `clips` found in `stretch`: the run of clips close together that matched
/// the most, with how many seconds did, when it's of a plausible length; after an intro, only
/// one starting right after it.
fn recap_in(clips: &mut [Segment], stretch: Segment, after_intro: bool) -> Option<(Segment, f64)> {
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut runs: Vec<(Segment, f64)> = Vec::new();
    for clip in clips.iter() {
        match runs.last_mut() {
            Some((span, matched)) if clip.start - span.end <= CLOSE => {
                // Clips of overlapping pieces count once.
                *matched += (clip.end - clip.start.max(span.end)).max(0.0);
                span.end = span.end.max(clip.end);
            }
            _ => runs.push((*clip, length(*clip))),
        }
    }
    runs.into_iter()
        .filter_map(|(mut span, matched)| {
            if span.start - stretch.start <= SNAP {
                span.start = stretch.start;
            }
            if stretch.end - span.end <= SNAP {
                span.end = stretch.end;
            }
            span.end = span.end.min(stretch.end);
            let length = length(span);
            let plausible = length >= RECAP_LENGTH.0 && length <= RECAP_LENGTH.1;
            let placed = !after_intro || span.start - stretch.start <= CLOSE;
            (plausible && placed).then_some((span, matched))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Keeps what was found in this version of a file, replacing any recap found before.
async fn record(
    pool: &SqlitePool,
    row: &Row,
    outcome: Result<Option<Segment>, String>,
) -> anyhow::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    sqlx::query(
        "INSERT INTO media_recap_scans (file_id, size, modified_at, scanned_at, version,
             intro_end, error)
         VALUES (?, ?, ?, ?, ?,
             (SELECT end_seconds FROM media_segments WHERE file_id = ? AND kind = 'intro'), ?)
         ON CONFLICT (file_id) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, scanned_at = excluded.scanned_at,
             version = excluded.version, intro_end = excluded.intro_end, error = excluded.error",
    )
    .bind(row.id)
    .bind(row.size)
    .bind(row.modified_at)
    .bind(unix_now())
    .bind(DETECTION)
    .bind(row.id)
    .bind(outcome.as_ref().err())
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM media_segments WHERE file_id = ? AND kind = 'recap'")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    if let Ok(Some(recap)) = outcome {
        sqlx::query(
            "INSERT INTO media_segments (file_id, kind, start_seconds, end_seconds)
             VALUES (?, 'recap', ?, ?)",
        )
        .bind(row.id)
        .bind(recap.start)
        .bind(recap.end)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests;
