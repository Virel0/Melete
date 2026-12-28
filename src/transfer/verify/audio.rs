//! Optional listening cues for one newly staged video.
//! An observation never changes the verification result.
use super::{Staged, VIDEO, has_extension};
use serde::Deserialize;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore};

const WINDOW: u64 = 30_000;
const LIMIT: u64 = 128 * 1024;

fn selected(files: &[Staged]) -> Option<&Path> {
    let mut videos = files
        .iter()
        .filter(|s| !s.extra && has_extension(&s.name, VIDEO));
    let path = videos.next()?.partial.as_deref()?;
    videos.next().is_none().then_some(path)
}

// Keep the opening sample. Add non-overlapping windows for longer videos,
// using the existing measurement, never an extra probe or the title's runtime.
fn starts(seconds: Option<f64>) -> Vec<u64> {
    let mut starts = vec![0];
    if let Some(s) = seconds.filter(|s| s.is_finite() && *s <= 86_400.0) {
        let end = (s * 1000.0) as u64;
        if end >= 3 * WINDOW {
            starts.push((end - WINDOW) / 2);
        }
        if end >= 2 * WINDOW {
            starts.push((end - WINDOW).min(end * 9 / 10));
        }
    }
    starts
}

/// At most three samples sharing one slot, one open file and one deadline.
pub(in crate::transfer) async fn observe(files: &[Staged], seconds: Option<f64>) -> Option<String> {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let helper = std::env::var_os("MELETE_PIERIA_AUDIO_CHECK")?;
    let path = selected(files)?;
    let _slot = SLOT.try_acquire().ok()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    sample(Path::new(&helper), path, seconds, deadline).await
}

async fn sample(
    helper: &Path,
    path: &Path,
    seconds: Option<f64>,
    deadline: tokio::time::Instant,
) -> Option<String> {
    use tokio::time::timeout_at;
    if !helper.is_absolute() {
        return None;
    }
    let file = timeout_at(deadline, open(path)).await.ok()??;
    let mut cues = Vec::new();
    for start in starts(seconds) {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        // A slow or unsupported seek cannot discard a cue already found.
        let Ok(Some(summary)) = timeout_at(deadline, inspect(helper, &file, start)).await else {
            break;
        };
        if let Some(cue) = summary.cue(start) {
            cues.push(cue);
        }
    }
    (!cues.is_empty()).then(|| cues.join(", "))
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    NearFullScale,
    Dropout,
    Jump,
    RepeatedAudio,
    TimelineGap,
    TimelineOverlap,
}

#[derive(Deserialize)]
struct Cue {
    kind: Kind,
    start_ms: u64,
}

#[derive(Deserialize)]
struct Evidence {
    findings: Vec<Cue>,
}

#[derive(Deserialize)]
struct Report {
    schema: u8,
    samples_per_channel: u64,
    decoded_frames_with_partial_damage: u64,
    evidence: Evidence,
}

struct Summary {
    first_ms: Option<u64>,
    kind: Option<Kind>,
    damaged: u64,
}

fn stamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

impl Summary {
    fn cue(&self, start: u64) -> Option<String> {
        let label = match self.kind {
            Some(Kind::NearFullScale) => "loud peak",
            Some(Kind::Dropout) => "possible dropout",
            Some(Kind::Jump) => "sudden change",
            Some(Kind::RepeatedAudio) => "repeated sound",
            Some(Kind::TimelineGap) => "timing gap",
            Some(Kind::TimelineOverlap) => "timing overlap",
            None if self.damaged > 0 => {
                return Some(format!("decoder damage near {}", stamp(start)));
            }
            None => return None,
        };
        let damage = if self.damaged > 0 {
            ", decoder damage"
        } else {
            ""
        };
        Some(format!("{} ({label}{damage})", stamp(self.first_ms?)))
    }
}

fn parse(bytes: &[u8], start: u64) -> Option<Summary> {
    let r: Report = serde_json::from_slice(bytes).ok()?;
    if r.schema != 1 || r.samples_per_channel == 0 {
        return None;
    }
    let range = start..start.checked_add(WINDOW)?;
    if r.evidence
        .findings
        .iter()
        .any(|c| !range.contains(&c.start_ms))
    {
        return None;
    }
    // A loud master can have many peaks before a more useful finding.
    let first = r
        .evidence
        .findings
        .into_iter()
        .min_by_key(|c| (c.kind == Kind::NearFullScale, c.start_ms));
    Some(Summary {
        first_ms: first.as_ref().map(|c| c.start_ms),
        kind: first.map(|c| c.kind),
        damaged: r.decoded_frames_with_partial_damage,
    })
}

async fn open(path: &Path) -> Option<std::fs::File> {
    let input = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .ok()?;
    if !input.metadata().await.ok()?.is_file() {
        return None;
    }
    Some(input.into_std().await)
}

async fn inspect(helper: &Path, file: &std::fs::File, start: u64) -> Option<Summary> {
    // The helper reopens this descriptor as a seekable regular file.
    // No library name, download path or server setting goes into its arguments.
    let mut child = Command::new(helper)
        .env_clear()
        .args([
            "audio-check",
            "--start-ms",
            &start.to_string(),
            "--duration-ms",
            &WINDOW.to_string(),
            "/proc/self/fd/0",
        ])
        .stdin(Stdio::from(file.try_clone().ok()?))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let n = child
        .stdout
        .take()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if n as u64 > LIMIT || !child.wait().await.ok()?.success() {
        return None;
    }
    parse(&bytes, start)
}

#[cfg(test)]
mod tests;
