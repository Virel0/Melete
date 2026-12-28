//! Reading one file from start to end, and telling from it whether the file is damaged: a video
//! or a track by ffmpeg, whose words are listened to; a book by its archive's own sums.

use std::process::{ExitStatus, Stdio};

use anyhow::Context;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Child;

use super::*;
use crate::library::health;
use crate::library::twice::unchanged;

/// How long ffmpeg reads before it's paused, and for how long: half the disk's time at most, so
/// what else needs it isn't held up.
const READS: Duration = Duration::from_secs(2);
/// The least a file may take to read before its library counts as stuck, and how many bytes a
/// second it has to manage beyond that.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
const SLOWEST: u64 = 500_000;
/// ffmpeg's exit status for a file that isn't what a demuxer can read.
const INVALID_DATA: i32 = 183;
/// Most bad frames a track in a lossy format may have: a tag or a cut at either end gives a few.
const LOSSY_SLIPS: usize = 10;

/// How reading a file went.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// It was read, and what's wrong with it if it's damaged.
    Whole(Option<String>),
    /// It can't be read now, and why.
    NotNow(String),
    /// Its library isn't responding.
    Down,
    /// The check was turned off meanwhile.
    Off,
}

/// Reads `file` whole.
pub(super) async fn read(pool: &SqlitePool, ffmpeg: &Path, file: &File) -> anyhow::Result<Reading> {
    let path = file.path();
    match as_scanned(file).await {
        Some(true) => {}
        other => return Ok(changed(other)),
    }
    let reading = if file.kind == "book" {
        let began = tokio::time::Instant::now();
        let at = path.clone();
        let sound = health::within(&path, PATIENCE, move || crate::books::archive::sound(&at));
        let reading = match sound.await {
            Err(_) => Reading::Down,
            Ok(Err(err)) => Reading::NotNow(err.to_string()),
            Ok(Ok(true)) => Reading::Whole(None),
            Ok(Ok(false)) => Reading::Whole(Some(format!(
                "{} is damaged: part of what's in it can't be read",
                file.name()
            ))),
        };
        tokio::time::sleep(began.elapsed()).await;
        reading
    } else {
        listen(pool, ffmpeg, file).await?
    };
    // One written to while it was read says nothing about the file it is now.
    Ok(match reading {
        Reading::Whole(damage) => match as_scanned(file).await {
            Some(true) => Reading::Whole(damage),
            other => changed(other),
        },
        other => other,
    })
}

fn changed(as_scanned: Option<bool>) -> Reading {
    match as_scanned {
        None => Reading::Down,
        Some(_) => Reading::NotNow("it's gone or has changed since the last scan".into()),
    }
}

/// Whether the file is as the scan saw it; None when its library isn't responding.
async fn as_scanned(file: &File) -> Option<bool> {
    let (path, size, modified) = (file.path(), file.size, file.modified_at);
    let at = path.clone();
    health::within(&path, health::LIMIT, move || {
        std::fs::metadata(&at).is_ok_and(|m| unchanged(&m, size, modified))
    })
    .await
    .ok()
}

/// Has ffmpeg read a video's streams, or decode a track, and hears what it says of them.
async fn listen(pool: &SqlitePool, ffmpeg: &Path, file: &File) -> anyhow::Result<Reading> {
    let mut child = crate::transcode::background(ffmpeg)
        .args(args(file))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("starting {}", ffmpeg.display()))?;
    let heard = tokio::spawn(hear(child.stderr.take()));
    let most = PATIENCE + Duration::from_secs(file.size.unsigned_abs() / SLOWEST);
    let mut reading_for = Duration::ZERO;
    let status = loop {
        let began = tokio::time::Instant::now();
        tokio::select! {
            status = child.wait() => {
                // A short file has its rest too.
                tokio::time::sleep(began.elapsed()).await;
                break status?;
            }
            () = tokio::time::sleep(READS) => {}
        }
        reading_for += READS;
        if reading_for > most {
            return Ok(Reading::Down);
        }
        pause(&child, true);
        tokio::time::sleep(READS).await;
        if !after_everyone(pool).await? {
            return Ok(Reading::Off);
        }
        pause(&child, false);
    };
    Ok(heard.await?.verdict(file, status))
}

fn pause(child: &Child, paused: bool) {
    let signal = if paused { libc::SIGSTOP } else { libc::SIGCONT };
    if let Some(pid) = child.id() {
        // SAFETY: kill(2) only sends a signal to our own child process.
        unsafe { libc::kill(pid as libc::pid_t, signal) };
    }
}

/// ffmpeg's arguments to read the file to its end and keep nothing. A video's streams aren't
/// decoded, but H.264 and HEVC are taken apart into their units, which finds a spoilt stretch
/// inside a frame.
fn args(file: &File) -> Vec<std::ffi::OsString> {
    let mut input = std::ffi::OsString::from("file:");
    input.push(file.path());
    let video = file.kind == "video";
    // "repeat": the same line twice is written twice, so it can be counted.
    let level = if video {
        "repeat+error"
    } else {
        "repeat+warning"
    };
    let mut args: Vec<std::ffi::OsString> = ["-nostdin", "-hide_banner", "-loglevel", level]
        .map(Into::into)
        .into();
    if !video {
        args.extend(["-err_detect", "crccheck+bitstream+buffer"].map(Into::into));
    }
    args.extend(["-threads", "1", "-i"].map(Into::into));
    args.push(input);
    if video {
        args.extend(["-map", "0:V:0?", "-map", "0:a?", "-c", "copy"].map(Into::into));
        let units = match file.codec.as_deref() {
            Some("h264") => Some("h264_mp4toannexb"),
            Some("hevc") => Some("hevc_mp4toannexb"),
            _ => None,
        };
        if let Some(units) = units {
            args.extend(["-bsf:v", units].map(Into::into));
        }
    } else {
        args.extend(["-map", "0:a:0"].map(Into::into));
    }
    args.extend(["-f", "null", "-nostats", "-progress", "pipe:2", "-"].map(Into::into));
    args
}

/// What ffmpeg said of a file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Heard {
    /// The file ends before what it holds does.
    cut: bool,
    /// How often a part couldn't be made out.
    broken: usize,
    /// The disk refused to be read.
    refused: bool,
    /// How long the file is was guessed, not read from it.
    guessed: bool,
    /// How far it got, in microseconds.
    reached: i64,
}

async fn hear(stderr: Option<impl AsyncRead + Unpin>) -> Heard {
    let mut heard = Heard::default();
    let Some(stderr) = stderr else { return heard };
    let mut lines = BufReader::new(stderr);
    let mut line = Vec::new();
    while matches!(lines.read_until(b'\n', &mut line).await, Ok(1..)) {
        heard.line(&String::from_utf8_lossy(&line));
        line.clear();
    }
    heard
}

impl Heard {
    fn line(&mut self, line: &str) {
        const CUT: [&str; 2] = ["File ended prematurely", "partial file"];
        // Only what damage was seen to give: ffmpeg also grumbles about files that play well.
        const BROKEN: [&str; 7] = [
            "invalid as first byte of an EBML number",
            "exceeds max length",
            "exceeds containing master element",
            "Invalid NAL unit size",
            "Error applying bitstream filters to a packet",
            "Decoding error",
            "Error submitting packet to decoder",
        ];
        let says = |words: &[&str]| words.iter().any(|w| line.contains(w));
        if let Some(at) = line.trim().strip_prefix("out_time_us=") {
            self.reached = at.parse().unwrap_or(self.reached);
        } else if says(&CUT) {
            self.cut = true;
        } else if says(&["Input/output error"]) {
            self.refused = true;
        } else if says(&["Estimating duration from bitrate"]) {
            self.guessed = true;
        } else if says(&BROKEN) {
            self.broken += 1;
        }
    }

    fn verdict(&self, file: &File, status: ExitStatus) -> Reading {
        let name = file.name();
        if self.refused {
            return Reading::NotNow("the disk couldn't read part of it".into());
        }
        if !status.success() {
            return match status.code() {
                Some(INVALID_DATA) => Reading::Whole(Some(format!(
                    "{name} can't be opened: it's damaged or cut short"
                ))),
                _ => Reading::NotNow(format!("ffmpeg gave up on it ({status})")),
            };
        }
        let reached = self.reached as f64 / 1e6;
        let of = file.seconds.filter(|s| *s > 0.0 && !self.guessed);
        let length = clock;
        let damage = if file.kind == "video" {
            if self.cut {
                Some(match of {
                    Some(all) if reached < all => format!(
                        "{name} is cut short: it stops at {} of {}",
                        length(reached),
                        length(all)
                    ),
                    _ => format!("{name} is cut short"),
                })
            } else {
                (self.broken > 0)
                    .then(|| format!("{name} is damaged partway: it may skip or freeze there"))
            }
        } else {
            let slips = if name.to_ascii_lowercase().ends_with(".flac") {
                0
            } else {
                LOSSY_SLIPS
            };
            let short = of.filter(|all| all - reached > (all * 0.02).max(5.0));
            match short {
                Some(all) => Some(format!(
                    "{name} is damaged or cut short: {} of its {} plays",
                    length(reached),
                    length(all)
                )),
                None => (self.broken > slips)
                    .then(|| format!("{name} is damaged partway: it may skip there")),
            }
        };
        Reading::Whole(damage)
    }
}
