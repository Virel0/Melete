//! Optional listening cues for the start of one newly staged video.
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

pub(super) async fn observe(files: &[Staged]) {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let Some(helper) = std::env::var_os("MELETE_PIERIA_AUDIO_CHECK") else {
        return;
    };
    let Some(path) = selected(files) else { return };
    let Ok(_slot) = SLOT.try_acquire() else {
        return;
    };
    let result =
        tokio::time::timeout(Duration::from_secs(5), inspect(Path::new(&helper), path)).await;
    match result {
        Ok(Some(summary)) if summary.kind.is_some() || summary.damaged > 0 => {
            tracing::info!(parent: None, first_ms = summary.first_ms, kind = ?summary.kind,
                damaged_frames = summary.damaged, "Staged audio sample, listen to confirm");
        }
        Ok(Some(_)) => {}
        _ => tracing::debug!(parent: None, "Staged audio sample unavailable"),
    }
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

fn parse(bytes: &[u8]) -> Option<Summary> {
    let r: Report = serde_json::from_slice(bytes).ok()?;
    if r.schema != 1 || r.samples_per_channel == 0 {
        return None;
    }
    let first = r.evidence.findings.into_iter().min_by_key(|c| c.start_ms);
    if first.as_ref().is_some_and(|c| c.start_ms >= WINDOW) {
        return None;
    }
    Some(Summary {
        first_ms: first.as_ref().map(|c| c.start_ms),
        kind: first.map(|c| c.kind),
        damaged: r.decoded_frames_with_partial_damage,
    })
}

async fn inspect(helper: &Path, path: &Path) -> Option<Summary> {
    if !helper.is_absolute() {
        return None;
    }
    let input = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .ok()?;
    if !input.metadata().await.ok()?.is_file() {
        return None;
    }
    // The helper reopens this descriptor as a seekable regular file.
    // No library name, download path or server setting goes into its arguments.
    let mut child = Command::new(helper)
        .env_clear()
        .args([
            "audio-check",
            "--duration-ms",
            &WINDOW.to_string(),
            "/proc/self/fd/0",
        ])
        .stdin(Stdio::from(input.into_std().await))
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
    parse(&bytes)
}

#[cfg(test)]
mod tests;
