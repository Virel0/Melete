//! Reading a file's container, duration and streams with ffprobe, and keeping the results.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use crate::db::unix_now;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

mod chapters;
mod picture;
#[cfg(feature = "pieria")]
pub(crate) mod pieria;
mod stored;
mod storing;

pub use chapters::*;
pub use picture::Picture;
pub use stored::store;
pub use storing::*;

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
/// ffprobe processes at once. Each mostly waits on the disk or the NAS.
const PARALLEL_PROBES: usize = 4;
const TEXT_SUBTITLES: &[&str] = &["subrip", "ass", "ssa", "mov_text", "webvtt", "text"];
/// An HEVC configuration record (`hvcC`) up to its count of parameter set arrays: one this
/// short lists none.
const HVCC_HEADER_BYTES: i64 = 23;

/// What ffprobe says about a video file, stored as JSON with the file's probe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// ffprobe's format name, e.g. "matroska,webm" or "mov,mp4,m4a,3gp,3g2,mj2".
    pub container: Option<String>,
    /// The length in seconds; None when ffprobe can't tell.
    pub duration_seconds: Option<f64>,
    /// The overall bit rate in bits per second; None when ffprobe can't tell.
    pub bit_rate: Option<i64>,
    /// The video streams, cover art left out.
    pub video: Vec<VideoStream>,
    /// The audio streams, in the file's order.
    pub audio: Vec<AudioStream>,
    /// The subtitle streams, in the file's order.
    pub subtitles: Vec<SubtitleStream>,
}

/// A video stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoStream {
    /// The stream's index in the file, as ffmpeg's `-map 0:<index>` takes it.
    pub index: i64,
    /// ffprobe's codec name, such as "h264" or "hevc"; "unknown" when ffprobe has none.
    pub codec: String,
    /// The codec profile, such as "Main 10".
    pub profile: Option<String>,
    /// The width in pixels.
    pub width: Option<i64>,
    /// The height in pixels.
    pub height: Option<i64>,
    /// ffprobe's pixel format, such as "yuv420p10le".
    pub pixel_format: Option<String>,
    /// Frames per second, to three decimals (23.976); None when ffprobe says 0/0.
    pub frame_rate: Option<f64>,
    /// "Dolby Vision", "HDR10" or "HLG"; `None` for SDR.
    pub hdr: Option<String>,
    /// For Dolby Vision, its profile and the picture players without it fall back to. Probes
    /// stored before this was recorded lack it, and are probed again.
    #[serde(default)]
    pub dolby_vision: Option<DolbyVision>,
    /// HEVC in an MP4 whose sample entry lists no parameter sets (VPS, SPS, PPS): they're only
    /// in the stream. Copied, it would reach players with an empty `hvcC`, which Apple's may
    /// refuse, so copy mode doesn't take it. Stored probes without it are probed again.
    #[serde(default)]
    pub parameter_sets_in_stream_only: bool,
    /// Each frame is two half-pictures taken one after the other, as old television and most
    /// broadcasts are: shown as it is on a screen, whatever moves has comb-like edges. Stored
    /// probes that could be and don't say are probed again.
    #[serde(default)]
    pub interlaced: bool,
}

/// What a Dolby Vision stream's configuration record says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DolbyVision {
    /// 5, 7, 8 and so on; `None` if the file doesn't say.
    pub profile: Option<i64>,
    /// What a player that ignores Dolby Vision shows: "hdr10", "hlg" or "sdr"; `None` when the
    /// base layer is Dolby Vision's own (profile 5), shown with wrong colours.
    pub fallback: Option<String>,
}

/// An audio stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioStream {
    /// The stream's index in the file, as ffmpeg's `-map 0:<index>` takes it.
    pub index: i64,
    /// ffprobe's codec name, such as "aac" or "truehd"; "unknown" when ffprobe has none.
    pub codec: String,
    /// The codec profile, such as "LC" or "DTS-HD MA".
    pub profile: Option<String>,
    /// How many channels it has.
    pub channels: Option<i64>,
    /// ffprobe's channel layout, such as "stereo" or "5.1(side)".
    pub channel_layout: Option<String>,
    /// The language tag, such as "eng"; None when it's missing, empty or "und".
    pub language: Option<String>,
    /// The stream's title tag, such as "Commentary"; None when it's missing or empty.
    pub title: Option<String>,
    /// Whether the file marks it as the default.
    pub default: bool,
    /// Bits per sample of a lossless codec (16, 24); None for lossy ones, and in probes stored
    /// before it was kept.
    #[serde(default)]
    pub bit_depth: Option<i64>,
}

/// Whether a subtitle track's title names it the signs and/or songs track: only the on-screen
/// text and the songs, as anime releases label it ("Signs & Songs", "Signs/Songs", "S&S",
/// "Signs") rather than flagging it forced; never one that also says it's full or dialogue.
pub fn names_signs(title: Option<&str>) -> bool {
    let Some(title) = title else {
        return false;
    };
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '&')
        .filter(|w| !w.is_empty())
        .collect();
    let signs = words.iter().any(|w| matches!(*w, "signs" | "sign" | "s&s"))
        || lower.contains("songs & signs")
        || lower.contains("songs/signs");
    let full = words
        .iter()
        .any(|w| matches!(*w, "full" | "dialogue" | "dialog"));
    signs && !full
}

/// A subtitle stream inside the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitleStream {
    /// The stream's index in the file, as ffmpeg's `-map 0:<index>` takes it.
    pub index: i64,
    /// ffprobe's codec name, such as "subrip" or "hdmv_pgs_subtitle"; "unknown" when it has none.
    pub codec: String,
    /// The language tag, such as "eng"; None when it's missing, empty or "und".
    pub language: Option<String>,
    /// The stream's title tag, such as "SDH"; None when it's missing or empty.
    pub title: Option<String>,
    /// Whether the file marks it as the default.
    pub default: bool,
    /// Whether the file marks it as forced: only the parts in another language.
    pub forced: bool,
    /// Text (SRT, ASS, WebVTT…) rather than pictures (PGS, VobSub).
    pub text: bool,
}

impl SubtitleStream {
    /// Whether it shows only the parts in another language: flagged forced, or named the signs
    /// and songs track ([`names_signs`]).
    pub fn counts_as_forced(&self) -> bool {
        self.forced || names_signs(self.title.as_deref())
    }
}

/// Why a file has no probe result; only `Failed` is stored.
#[derive(Debug)]
pub enum ProbeError {
    /// ffprobe itself can't run; nothing about the file is known.
    Unavailable(anyhow::Error),
    /// Took too long, probably a slow disk; worth trying again later.
    TimedOut,
    /// The file couldn't be read (share down, permissions) or ffprobe died without a verdict;
    /// says nothing about the file, so it is tried again later.
    Unreadable(String),
    /// ffprobe ran and rejected the file.
    Failed(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(err) => write!(f, "ffprobe can't run: {err:#}"),
            Self::TimedOut => write!(f, "ffprobe took over {} s", PROBE_TIMEOUT.as_secs()),
            Self::Unreadable(reason) => write!(f, "couldn't read the file: {reason}"),
            Self::Failed(reason) => write!(f, "ffprobe rejected the file: {reason}"),
        }
    }
}

/// Runs ffprobe on one file, within a minute.
///
/// # Errors
///
/// [`ProbeError::Failed`] only when ffprobe rejected a file it could read; the other cases
/// say nothing about the file.
pub async fn probe(ffprobe: &Path, file: &Path) -> Result<MediaInfo, ProbeError> {
    let output = run_ffprobe(ffprobe, file).await?;
    parse(&output).map_err(|err| ProbeError::Failed(format!("{err:#}")))
}

/// ffprobe's JSON for a file: format, streams and chapters.
async fn run_ffprobe(ffprobe: &Path, file: &Path) -> Result<Vec<u8>, ProbeError> {
    // Only a file we can open is worth asking ffprobe about: a dropped share or a permissions
    // problem would otherwise be recorded as a broken file and never retried.
    if let Err(why) = crate::library::health::opens(file).await {
        return Err(ProbeError::Unreadable(why));
    }
    // "file:" keeps a name with a colon from being read as a protocol.
    let mut input = std::ffi::OsString::from("file:");
    input.push(file);
    let mut command = Command::new(ffprobe);
    command
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
        ])
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = match tokio::time::timeout(PROBE_TIMEOUT, command.output()).await {
        Err(_) => return Err(ProbeError::TimedOut),
        Ok(Err(err)) => {
            let err = anyhow::Error::from(err).context(format!("starting {}", ffprobe.display()));
            return Err(ProbeError::Unavailable(err));
        }
        Ok(Ok(output)) => output,
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        // Killed (out of memory, say) or silent: no verdict on the file.
        if output.status.code().is_none() || stderr.is_empty() {
            let reason = format!("ffprobe ended without a verdict ({})", output.status);
            return Err(ProbeError::Unreadable(reason));
        }
        // A share that dropped mid-probe looks like a read error; only a file that is still
        // readable has really been rejected.
        if let Err(why) = crate::library::health::opens(file).await {
            return Err(ProbeError::Unreadable(why));
        }
        return Err(ProbeError::Failed(stderr.chars().take(500).collect()));
    }
    Ok(output.stdout)
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
}

#[derive(Deserialize)]
struct RawStream {
    index: i64,
    codec_type: Option<String>,
    codec_name: Option<String>,
    profile: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    pix_fmt: Option<String>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    channels: Option<i64>,
    channel_layout: Option<String>,
    bits_per_raw_sample: Option<String>,
    bits_per_sample: Option<i64>,
    color_transfer: Option<String>,
    extradata_size: Option<i64>,
    field_order: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    tags: HashMap<String, String>,
    #[serde(default)]
    disposition: HashMap<String, i64>,
    #[serde(default)]
    side_data_list: Vec<HashMap<String, Value>>,
}

impl RawStream {
    /// The bits per sample a lossless codec keeps: ffprobe's raw sample size (FLAC, ALAC), else
    /// its sample size (PCM). Lossy codecs report neither, or 0.
    fn bit_depth(&self) -> Option<i64> {
        self.bits_per_raw_sample
            .as_deref()
            .and_then(|bits| bits.parse().ok())
            .or(self.bits_per_sample)
            .filter(|&bits| bits > 0)
    }

    /// Tag names vary in case between containers ("language", "LANGUAGE").
    fn tag(&self, name: &str) -> Option<String> {
        self.tags
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .filter(|v| !v.is_empty() && v != "und")
    }

    /// How long the stream runs: ffprobe's own figure (MP4), else Matroska's `DURATION` tag
    /// ("00:23:37.083000000").
    fn seconds(&self) -> Option<f64> {
        let tagged = || {
            let tag = self.tag("duration")?;
            let mut parts = tag.rsplit(':');
            let seconds: f64 = parts.next()?.parse().ok()?;
            let minutes: f64 = parts.next().map_or(Some(0.0), |m| m.parse().ok())?;
            let hours: f64 = parts.next().map_or(Some(0.0), |h| h.parse().ok())?;
            Some(hours * 3600.0 + minutes * 60.0 + seconds)
        };
        self.duration
            .as_deref()
            .and_then(|d| d.parse().ok())
            .or_else(tagged)
            .filter(|s: &f64| s.is_finite() && *s > 0.0)
    }

    fn flag(&self, name: &str) -> bool {
        self.disposition.get(name).is_some_and(|&v| v != 0)
    }

    fn dovi(&self) -> Option<&HashMap<String, Value>> {
        self.side_data_list.iter().find(|d| {
            d.get("side_data_type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.contains("DOVI"))
        })
    }

    fn dolby_vision(&self) -> Option<DolbyVision> {
        let record = self.dovi()?;
        let number = |key: &str| record.get(key).and_then(Value::as_i64);
        // dv_bl_signal_compatibility_id: what the base layer is on its own.
        let fallback = match number("dv_bl_signal_compatibility_id") {
            Some(1 | 6) => Some("hdr10"),
            Some(2) => Some("sdr"),
            Some(4) => Some("hlg"),
            _ => None,
        };
        Some(DolbyVision {
            profile: number("dv_profile"),
            fallback: fallback.map(Into::into),
        })
    }

    /// HEVC in an MP4 whose `hvcC` ends before any parameter set; `false` when ffprobe doesn't
    /// give the record's size. Matroska's codec private data carries them.
    fn parameter_sets_in_stream_only(&self, mp4: bool) -> bool {
        mp4 && self.codec_name.as_deref() == Some("hevc")
            && self
                .extradata_size
                .is_some_and(|size| size <= HVCC_HEADER_BYTES)
    }

    /// Which half-picture comes first, as stored and as shown; "progressive" or "unknown" when
    /// there are none, or ffprobe can't tell.
    fn interlaced(&self) -> bool {
        matches!(self.field_order.as_deref(), Some("tt" | "bb" | "tb" | "bt"))
    }

    fn hdr(&self) -> Option<String> {
        if self.dovi().is_some() {
            return Some("Dolby Vision".into());
        }
        match self.color_transfer.as_deref() {
            Some("smpte2084") => Some("HDR10".into()),
            Some("arib-std-b67") => Some("HLG".into()),
            _ => None,
        }
    }
}

/// "24000/1001" as 23.976; `None` for "0/0".
fn frame_rate(rate: Option<&str>) -> Option<f64> {
    let (num, den) = rate?.split_once('/')?;
    let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok()?);
    (num > 0.0 && den > 0.0).then(|| (num / den * 1000.0).round() / 1000.0)
}

/// Reads ffprobe's JSON output (`-show_format -show_streams`).
///
/// # Errors
///
/// Fails when the output isn't JSON of that shape.
pub fn parse(json: &[u8]) -> anyhow::Result<MediaInfo> {
    let raw: Raw = serde_json::from_slice(json).context("reading ffprobe's output")?;
    let format = raw.format;
    let mut info = MediaInfo {
        container: format.as_ref().and_then(|f| f.format_name.clone()),
        duration_seconds: format
            .as_ref()
            .and_then(|f| f.duration.as_deref()?.parse().ok()),
        bit_rate: format
            .as_ref()
            .and_then(|f| f.bit_rate.as_deref()?.parse().ok()),
        video: Vec::new(),
        audio: Vec::new(),
        subtitles: Vec::new(),
    };
    let mp4 = info
        .container
        .as_deref()
        .is_some_and(|c| c.split(',').any(|f| matches!(f, "mov" | "mp4")));
    for s in &raw.streams {
        // ffprobe leaves out codec_name for codecs it doesn't know; keep the stream anyway, so
        // a file doesn't look like it has no audio.
        let codec = s.codec_name.clone().unwrap_or_else(|| "unknown".into());
        match s.codec_type.as_deref() {
            // Cover art is stored as a one-frame video stream.
            Some("video") if !s.flag("attached_pic") => info.video.push(VideoStream {
                index: s.index,
                codec,
                profile: s.profile.clone(),
                width: s.width,
                height: s.height,
                pixel_format: s.pix_fmt.clone(),
                frame_rate: frame_rate(s.avg_frame_rate.as_deref())
                    .or_else(|| frame_rate(s.r_frame_rate.as_deref())),
                hdr: s.hdr(),
                dolby_vision: s.dolby_vision(),
                parameter_sets_in_stream_only: s.parameter_sets_in_stream_only(mp4),
                interlaced: s.interlaced(),
            }),
            Some("audio") => info.audio.push(AudioStream {
                index: s.index,
                codec,
                profile: s.profile.clone(),
                channels: s.channels,
                channel_layout: s.channel_layout.clone(),
                language: s.tag("language"),
                title: s.tag("title"),
                default: s.flag("default"),
                bit_depth: s.bit_depth(),
            }),
            Some("subtitle") => info.subtitles.push(SubtitleStream {
                index: s.index,
                text: TEXT_SUBTITLES.contains(&codec.as_str()),
                codec,
                language: s.tag("language"),
                title: s.tag("title"),
                default: s.flag("default"),
                forced: s.flag("forced"),
            }),
            _ => {}
        }
    }
    // The video's own length, not the file's: Matroska's runs to its longest track, and one
    // subtitle line timed past the end stretches it by minutes. Only ever shorter than the
    // file's (a stale tag can't lengthen it), and the file's when the video's isn't known.
    let video = raw
        .streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("video") && !s.flag("attached_pic"))
        .filter_map(RawStream::seconds)
        .reduce(f64::max);
    if let Some(video) = video {
        info.duration_seconds = Some(info.duration_seconds.map_or(video, |f| f.min(video)));
    }
    Ok(info)
}

#[cfg(test)]
pub mod testing {
    use std::path::{Path, PathBuf};

    /// A 2-second H.264 clip with stereo English AAC and a forced French SRT, made with the
    /// local ffmpeg (a test prerequisite, like ffprobe).
    /// A `seconds`-long 320x240 H.264 clip with stereo AAC, for transcoding tests.
    pub fn make_long_clip(dir: &Path, seconds: u32) -> PathBuf {
        let clip = dir.join("long.mkv");
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("testsrc=size=320x240:rate=24:duration={seconds}"))
            .args(["-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=440:duration={seconds}"))
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .args(["-c:a", "aac", "-ac", "2"])
            .arg(&clip)
            .status()
            .expect("ffmpeg is installed");
        assert!(status.success());
        clip
    }

    /// A 2-second interlaced clip, 720x576 at 25 frames a second, as a PAL DVD's: the picture
    /// moves between the halves of each frame.
    pub fn make_interlaced_clip(dir: &Path) -> PathBuf {
        let clip = dir.join("interlaced.mkv");
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=720x576:rate=50:duration=2")
            .args(["-vf", "tinterlace=interleave_top,setfield=tff"])
            .args(["-c:v", "mpeg2video", "-flags", "+ildct+ilme"])
            .args(["-b:v", "6M"])
            .arg(&clip)
            .status()
            .expect("ffmpeg is installed");
        assert!(status.success());
        clip
    }

    /// A 2-second 320x240 HEVC clip named `name`, its parameter sets repeated in the stream at
    /// every keyframe as well as in the container's own record, with `args` before the output.
    pub fn make_hevc_clip(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
        let clip = dir.join(name);
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x240:rate=24:duration=2")
            .args([
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .args(["-x265-params", "log-level=error:repeat-headers=1"])
            .args(args)
            .arg(&clip)
            .status()
            .expect("ffmpeg is installed");
        assert!(status.success());
        clip
    }

    /// Takes the parameter sets out of an MP4's `hvcC`, leaving them only in the stream, as
    /// some muxers do: the record keeps its 23-byte header and says it has no arrays, and the
    /// bytes freed become a `free` box, so no other size or offset changes.
    pub fn empty_hvcc(mp4: &Path) {
        let mut bytes = std::fs::read(mp4).unwrap();
        let size_at =
            |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        // Inside the index (moov) only: the stream's bytes could hold the same four letters.
        let mut moov = 0;
        while &bytes[moov + 4..moov + 8] != b"moov" {
            moov += size_at(&bytes, moov);
        }
        let end = moov + size_at(&bytes, moov);
        let name_at = bytes[moov..end]
            .windows(4)
            .position(|w| w == b"hvcC")
            .expect("an hvcC in the index");
        let at = moov + name_at - 4;
        let size = size_at(&bytes, at);
        let kept = 8 + 23;
        assert!(size >= kept + 8, "room for a free box");
        bytes[at..at + 4].copy_from_slice(&(kept as u32).to_be_bytes());
        // numOfArrays, the header's last byte.
        bytes[at + kept - 1] = 0;
        let free = at + kept;
        bytes[free..free + 4].copy_from_slice(&((size - kept) as u32).to_be_bytes());
        bytes[free + 4..free + 8].copy_from_slice(b"free");
        bytes[free + 8..at + size].fill(0);
        std::fs::write(mp4, bytes).unwrap();
    }

    pub fn make_clip(dir: &Path) -> PathBuf {
        let srt = dir.join("s.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nHello\n").unwrap();
        let clip = dir.join("clip.mkv");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x240:rate=24:duration=2",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-i"])
            .arg(&srt)
            .args([
                "-map", "0", "-map", "1", "-map", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p",
            ])
            .args([
                "-c:a",
                "aac",
                "-ac",
                "2",
                "-c:s",
                "srt",
                "-metadata:s:a:0",
                "language=eng",
            ])
            .args([
                "-metadata:s:s:0",
                "language=fre",
                "-disposition:s:0",
                "forced",
            ])
            .arg(&clip)
            .status()
            .expect("ffmpeg is installed");
        assert!(status.success());
        clip
    }
}

#[cfg(test)]
mod tests {
    use super::testing::make_clip;
    use super::*;
    use crate::db;
    use crate::library::{LibraryConfig, LibraryKind, sync_config};

    #[tokio::test]
    async fn probes_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let clip = make_clip(dir.path());
        let info = probe(Path::new("ffprobe"), &clip).await.unwrap();
        assert_eq!(info.container.as_deref(), Some("matroska,webm"));
        assert!((info.duration_seconds.unwrap() - 2.0).abs() < 0.1);
        assert_eq!(
            info.video,
            vec![VideoStream {
                index: 0,
                codec: "h264".into(),
                profile: Some("High".into()),
                width: Some(320),
                height: Some(240),
                pixel_format: Some("yuv420p".into()),
                frame_rate: Some(24.0),
                hdr: None,
                dolby_vision: None,
                parameter_sets_in_stream_only: false,
                interlaced: false,
            }]
        );
        assert_eq!(info.audio.len(), 1);
        assert_eq!(
            (info.audio[0].codec.as_str(), info.audio[0].channels),
            ("aac", Some(2))
        );
        assert_eq!(info.audio[0].language.as_deref(), Some("eng"));
        assert_eq!(
            info.subtitles,
            vec![SubtitleStream {
                index: 2,
                codec: "subrip".into(),
                language: Some("fre".into()),
                title: None,
                default: false,
                forced: true,
                text: true,
            }]
        );
    }

    #[tokio::test]
    async fn finds_hevc_whose_parameter_sets_are_only_in_the_stream() {
        use super::testing::{empty_hvcc, make_hevc_clip};

        let dir = tempfile::tempdir().unwrap();
        let in_stream = make_hevc_clip(dir.path(), "hev1.mp4", &["-tag:v", "hev1"]);
        empty_hvcc(&in_stream);
        let hvc1 = make_hevc_clip(dir.path(), "hvc1.mp4", &["-tag:v", "hvc1"]);
        let hev1 = make_hevc_clip(dir.path(), "full-hev1.mp4", &["-tag:v", "hev1"]);
        let mkv = make_hevc_clip(dir.path(), "hevc.mkv", &[]);
        let mut seen = Vec::new();
        for clip in [&in_stream, &hvc1, &hev1, &mkv] {
            let info = probe(Path::new("ffprobe"), clip).await.unwrap();
            let video = &info.video[0];
            assert_eq!((video.codec.as_str(), video.width), ("hevc", Some(320)));
            seen.push(video.parameter_sets_in_stream_only);
        }
        assert_eq!(seen, [true, false, false, false]);
    }

    #[test]
    fn only_an_mp4s_hevc_record_without_parameter_sets_counts() {
        let stream = |index: i64, codec: &str, extradata: &str| {
            format!(
                r#"{{"index": {index}, "codec_type": "video", "codec_name": "{codec}" {extradata}}}"#
            )
        };
        let file = |container: &str| {
            format!(
                r#"{{"format": {{"format_name": "{container}"}}, "streams": [{}, {}, {}, {}]}}"#,
                stream(0, "hevc", r#", "extradata_size": 23"#),
                stream(1, "hevc", r#", "extradata_size": 111"#),
                stream(2, "hevc", ""),
                stream(3, "h264", r#", "extradata_size": 0"#),
            )
        };
        let flags = |container: &str| -> Vec<bool> {
            let info = parse(file(container).as_bytes()).unwrap();
            info.video
                .iter()
                .map(|v| v.parameter_sets_in_stream_only)
                .collect()
        };
        assert_eq!(
            flags("mov,mp4,m4a,3gp,3g2,mj2"),
            [true, false, false, false]
        );
        assert_eq!(flags("matroska,webm"), [false; 4], "Matroska carries them");
    }

    #[tokio::test]
    async fn names_with_colons_are_files_not_protocols() {
        let dir = tempfile::tempdir().unwrap();
        let clip = make_clip(dir.path());
        let colon = dir.path().join("Star Wars: Episode IV.mkv");
        std::fs::rename(&clip, &colon).unwrap();
        assert!(probe(Path::new("ffprobe"), &colon).await.is_ok());
    }

    /// A downloaded "video" can be a playlist in disguise, naming addresses for ffmpeg to open.
    #[tokio::test]
    async fn a_playlist_disguised_as_a_video_reaches_no_address() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let there = format!("http://{}/x.ts", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let secret = make_clip(dir.path());
        let library = dir.path().join("library");
        std::fs::create_dir(&library).unwrap();
        let disguises = [
            format!("ffconcat version 1.0\nfile '{there}'\n"),
            format!("ffconcat version 1.0\nfile 'file:{}'\n", secret.display()),
            format!("#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\n{there}\n#EXT-X-ENDLIST\n"),
            format!(
                "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" \
                 type=\"static\"><Period><AdaptationSet><Representation id=\"1\"><BaseURL>{there}\
                 </BaseURL></Representation></AdaptationSet></Period></MPD>"
            ),
        ];
        for (n, text) in disguises.iter().enumerate() {
            let file = library.join(format!("Movie {n}.mkv"));
            std::fs::write(&file, text).unwrap();
            let read = probe(Path::new("ffprobe"), &file).await;
            assert!(
                read.is_err() || read.is_ok_and(|info| info.video.is_empty()),
                "read as a video: {text}"
            );
        }
        let asked = tokio::time::timeout(std::time::Duration::from_millis(200), listener.accept());
        assert!(asked.await.is_err(), "it opened the address");
    }

    #[tokio::test]
    async fn broken_files_and_missing_ffprobe_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.mkv");
        std::fs::write(&junk, b"not a video").unwrap();
        assert!(matches!(
            probe(Path::new("ffprobe"), &junk).await,
            Err(ProbeError::Failed(_))
        ));
        assert!(matches!(
            probe(Path::new("/nonexistent/ffprobe"), &junk).await,
            Err(ProbeError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn unreadable_files_are_retried_not_recorded_as_broken() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let pool = db::open_in_memory().await;
        // "gone.mkv" is in the database but not on disk, as when the share drops.
        library_with(
            &pool,
            dir.path(),
            &[("gone.mkv", b""), ("locked.mkv", b"junk")],
        )
        .await;
        let locked = dir.path().join("locked.mkv");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();

        assert!(matches!(
            probe(Path::new("ffprobe"), &dir.path().join("gone.mkv")).await,
            Err(ProbeError::Unreadable(_))
        ));
        let report = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            report,
            ProbeReport {
                probed: 0,
                failed: 0,
                retry_later: 2
            }
        );
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM media_probes")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, 0, "nothing recorded as broken");
    }

    #[test]
    fn streams_with_unknown_codecs_are_kept() {
        let json = br#"{"streams": [{"index": 1, "codec_type": "audio", "channels": 6}]}"#;
        let info = parse(json).unwrap();
        assert_eq!(info.audio[0].codec, "unknown");
        assert_eq!(info.audio[0].channels, Some(6));
    }

    #[test]
    fn detects_hdr_and_skips_cover_art() {
        let json = br#"{"format": {"format_name": "matroska,webm", "duration": "7200.5"},
            "streams": [
              {"index": 0, "codec_type": "video", "codec_name": "hevc", "color_transfer": "smpte2084",
               "avg_frame_rate": "24000/1001"},
              {"index": 1, "codec_type": "video", "codec_name": "hevc",
               "side_data_list": [{"side_data_type": "DOVI configuration record", "dv_profile": 8}]},
              {"index": 2, "codec_type": "video", "codec_name": "hevc", "color_transfer": "arib-std-b67"},
              {"index": 3, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}},
              {"index": 4, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle",
               "tags": {"LANGUAGE": "und"}},
              {"index": 5, "codec_type": "attachment"}
            ]}"#;
        let info = parse(json).unwrap();
        let hdr: Vec<Option<&str>> = info.video.iter().map(|v| v.hdr.as_deref()).collect();
        assert_eq!(hdr, [Some("HDR10"), Some("Dolby Vision"), Some("HLG")]);
        assert_eq!(info.video[0].frame_rate, Some(23.976));
        assert_eq!(info.duration_seconds, Some(7200.5));
        assert!(!info.subtitles[0].text);
        assert_eq!(info.subtitles[0].language, None, "und means unknown");
    }

    #[test]
    fn runs_as_long_as_its_video_not_a_late_subtitle() {
        // An episode whose sixth subtitle track has a line timed nine minutes past the end:
        // Matroska's length runs to it.
        let json = br#"{"format": {"format_name": "matroska,webm", "duration": "1971.110000"},
            "streams": [
              {"index": 0, "codec_type": "video", "codec_name": "hevc",
               "tags": {"DURATION": "00:23:37.083000000"}},
              {"index": 1, "codec_type": "audio", "tags": {"DURATION": "00:23:38.901000000"}},
              {"index": 6, "codec_type": "subtitle", "codec_name": "ass",
               "tags": {"DURATION": "00:32:49.910000000"}},
              {"index": 9, "codec_type": "video", "codec_name": "mjpeg",
               "disposition": {"attached_pic": 1}, "tags": {"DURATION": "01:00:00.000000000"}}
            ]}"#;
        let info = parse(json).unwrap();
        assert!((info.duration_seconds.unwrap() - 1417.083).abs() < 0.001);

        // ffprobe's own figure (MP4) is the video's too.
        let mp4 = br#"{"format": {"duration": "600.0"},
            "streams": [{"index": 0, "codec_type": "video", "duration": "590.5"}]}"#;
        assert_eq!(parse(mp4).unwrap().duration_seconds, Some(590.5));

        // A video tag longer than the file is stale: never lengthens it.
        let stale = br#"{"format": {"duration": "600.0"},
            "streams": [{"index": 0, "codec_type": "video", "tags": {"DURATION": "00:30:00.000000000"}}]}"#;
        assert_eq!(parse(stale).unwrap().duration_seconds, Some(600.0));

        // No video length known, or none to read: the file's.
        let untagged = br#"{"format": {"duration": "600.0"},
            "streams": [{"index": 0, "codec_type": "video", "tags": {"DURATION": "soon"}}]}"#;
        assert_eq!(parse(untagged).unwrap().duration_seconds, Some(600.0));
        let music = br#"{"format": {"duration": "240.0"},
            "streams": [{"index": 0, "codec_type": "audio", "duration": "239.0"}]}"#;
        assert_eq!(parse(music).unwrap().duration_seconds, Some(240.0));
    }

    #[tokio::test]
    async fn probes_a_real_file_by_its_video_when_a_subtitle_runs_late() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("late.srt");
        std::fs::write(
            &srt,
            "1\n00:00:00,000 --> 00:00:01,000\nHello\n\n2\n00:00:09,000 --> 00:00:10,000\nLate\n",
        )
        .unwrap();
        let clip = dir.path().join("late.mkv");
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x240:rate=24:duration=2")
            .arg("-i")
            .arg(&srt)
            .args([
                "-map", "0", "-map", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:s", "srt",
            ])
            .arg(&clip)
            .status()
            .expect("ffmpeg is installed");
        assert!(status.success());
        let info = probe(Path::new("ffprobe"), &clip).await.unwrap();
        let seconds = info.duration_seconds.unwrap();
        assert!(
            (seconds - 2.0).abs() < 0.2,
            "the video's 2 s, not the subtitle's 10: {seconds}"
        );
    }

    async fn library_with(pool: &SqlitePool, dir: &Path, files: &[(&str, &[u8])]) {
        sync_config(
            pool,
            &[LibraryConfig {
                name: "movies".into(),
                kind: LibraryKind::Movies,
                path: dir.into(),
            }],
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation) VALUES (1, 1, 'M', 'M', 1)")
            .execute(pool)
            .await
            .unwrap();
        for (i, (name, bytes)) in files.iter().enumerate() {
            if !bytes.is_empty() {
                std::fs::write(dir.join(name), bytes).unwrap();
            }
            sqlx::query(
                "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                     first_seen_generation, seen_generation) VALUES (?, 1, ?, 1, 1, 1, 1, 1)",
            )
            .bind(i as i64 + 1)
            .bind(name)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn probes_pending_files_once_and_again_when_they_change() {
        let dir = tempfile::tempdir().unwrap();
        let clip = std::fs::read(make_clip(dir.path())).unwrap();
        let pool = db::open_in_memory().await;
        library_with(
            &pool,
            dir.path(),
            &[("good.mkv", &clip), ("bad.mkv", b"junk")],
        )
        .await;

        let report = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(
            report,
            ProbeReport {
                probed: 1,
                failed: 1,
                retry_later: 0
            }
        );
        let again = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(again, ProbeReport::default(), "nothing changed");

        sqlx::query("UPDATE media_files SET size = 2 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        let changed = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(changed.probed, 1);
        let duration: f64 = sqlx::query_scalar(
            "SELECT json_extract(info, '$.duration_seconds') FROM media_probes WHERE file_id = 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!((duration - 2.0).abs() < 0.1);
    }

    #[test]
    fn records_the_dolby_vision_profile_and_its_fallback() {
        let stream = |index: i64, record: &str| {
            format!(
                r#"{{"index": {index}, "codec_type": "video", "codec_name": "hevc", "color_transfer": "smpte2084",
                     "side_data_list": [{{"side_data_type": "DOVI configuration record", {record}}}]}}"#
            )
        };
        let json = format!(
            r#"{{"format": {{"format_name": "matroska,webm"}}, "streams": [{}, {}, {}, {}, {}, {},
                {{"index": 6, "codec_type": "video", "codec_name": "hevc", "color_transfer": "smpte2084"}}]}}"#,
            stream(0, r#""dv_profile": 5, "dv_bl_signal_compatibility_id": 0"#),
            stream(1, r#""dv_profile": 8, "dv_bl_signal_compatibility_id": 1"#),
            stream(2, r#""dv_profile": 7, "dv_bl_signal_compatibility_id": 6"#),
            stream(3, r#""dv_profile": 8, "dv_bl_signal_compatibility_id": 4"#),
            stream(4, r#""dv_profile": 8, "dv_bl_signal_compatibility_id": 2"#),
            stream(5, r#""rpu_present_flag": 1"#),
        );
        let info = parse(json.as_bytes()).unwrap();
        let seen: Vec<(Option<i64>, Option<&str>, Picture)> = info
            .video
            .iter()
            .map(|v| {
                let dv = v.dolby_vision.as_ref();
                (
                    dv.and_then(|d| d.profile),
                    dv.and_then(|d| d.fallback.as_deref()),
                    v.picture(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (Some(5), None, Picture::DolbyVisionOnly),
                (Some(8), Some("hdr10"), Picture::Hdr10),
                (Some(7), Some("hdr10"), Picture::Hdr10),
                (Some(8), Some("hlg"), Picture::Hlg),
                (Some(8), Some("sdr"), Picture::Sdr),
                (None, None, Picture::DolbyVisionOnly),
                (None, None, Picture::Hdr10),
            ]
        );
        assert!(info.video[6].dolby_vision.is_none(), "plain HDR10");
        // Probes stored before the profile was recorded read as Dolby Vision only.
        let old: VideoStream = serde_json::from_str(
            r#"{"index": 0, "codec": "hevc", "profile": null, "width": null, "height": null,
                "pixel_format": null, "frame_rate": null, "hdr": "Dolby Vision"}"#,
        )
        .unwrap();
        assert_eq!(old.picture(), Picture::DolbyVisionOnly);
    }

    #[tokio::test]
    async fn dolby_vision_probed_before_its_profile_was_recorded_is_probed_again() {
        let dir = tempfile::tempdir().unwrap();
        let clip = std::fs::read(make_clip(dir.path())).unwrap();
        let pool = db::open_in_memory().await;
        library_with(&pool, dir.path(), &[("a.mkv", &clip), ("b.mkv", &clip)]).await;
        probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        // File 1 as an older Melete stored it: Dolby Vision, no profile.
        let old = r#"{"container": "matroska,webm", "duration_seconds": 2.0, "bit_rate": null,
            "video": [{"index": 0, "codec": "hevc", "profile": null, "width": null, "height": null,
                       "pixel_format": null, "frame_rate": null, "hdr": "Dolby Vision"}],
            "audio": [], "subtitles": []}"#;
        sqlx::query("UPDATE media_probes SET info = ? WHERE file_id = 1")
            .bind(old)
            .execute(&pool)
            .await
            .unwrap();
        let again = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(again.probed, 1, "only the old Dolby Vision probe");
        assert_eq!(
            probe_pending(&pool, Path::new("ffprobe")).await.unwrap(),
            ProbeReport::default()
        );
    }

    #[tokio::test]
    async fn mp4_hevc_probed_before_its_parameter_sets_were_checked_is_probed_again() {
        let dir = tempfile::tempdir().unwrap();
        let clip = std::fs::read(make_clip(dir.path())).unwrap();
        let pool = db::open_in_memory().await;
        library_with(&pool, dir.path(), &[("a.mkv", &clip), ("b.mkv", &clip)]).await;
        probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        // File 1 as an older Melete stored HEVC in an MP4, and file 2 HEVC in Matroska.
        let old = |container: &str| {
            format!(
                r#"{{"container": "{container}", "duration_seconds": 2.0, "bit_rate": null,
                    "video": [{{"index": 0, "codec": "hevc", "profile": null, "width": null,
                                "height": null, "pixel_format": null, "frame_rate": null,
                                "hdr": null, "dolby_vision": null}}],
                    "audio": [], "subtitles": []}}"#
            )
        };
        for (id, container) in [(1, "mov,mp4,m4a,3gp,3g2,mj2"), (2, "matroska,webm")] {
            sqlx::query("UPDATE media_probes SET info = ? WHERE file_id = ?")
                .bind(old(container))
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let again = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(again.probed, 1, "only the MP4");
        assert_eq!(
            probe_pending(&pool, Path::new("ffprobe")).await.unwrap(),
            ProbeReport::default()
        );
    }

    #[tokio::test]
    async fn only_what_could_be_interlaced_is_probed_again_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let clip = std::fs::read(super::testing::make_interlaced_clip(dir.path())).unwrap();
        let pool = db::open_in_memory().await;
        let names = ["dvd.mkv", "film.mkv", "web.mkv", "modern.mkv"];
        library_with(&pool, dir.path(), &names.map(|name| (name, &clip[..]))).await;
        probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        // As an older Melete stored them.
        for (name, codec, height, rate) in [
            ("dvd.mkv", "mpeg2video", 576, 25.0),
            ("film.mkv", "h264", 1080, 23.976),
            ("web.mkv", "h264", 720, 25.0),
            ("modern.mkv", "hevc", 1080, 25.0),
        ] {
            sqlx::query(
                "UPDATE media_probes SET info = json_set(json_remove(info, '$.video[0].interlaced'),
                     '$.video[0].codec', ?, '$.video[0].height', ?, '$.video[0].frame_rate', ?)
                 WHERE file_id = (SELECT id FROM media_files WHERE rel_path LIKE '%' || ?)",
            )
            .bind(codec)
            .bind(height)
            .bind(rate)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        }
        let again = probe_pending(&pool, Path::new("ffprobe")).await.unwrap();
        assert_eq!(again.probed, 1, "only the DVD's");
        let known: bool = sqlx::query_scalar(
            "SELECT json_extract(p.info, '$.video[0].interlaced') FROM media_probes p
             JOIN media_files f ON f.id = p.file_id WHERE f.rel_path LIKE '%dvd.mkv'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(known);
        assert_eq!(
            probe_pending(&pool, Path::new("ffprobe")).await.unwrap(),
            ProbeReport::default()
        );
    }

    #[tokio::test]
    async fn a_missing_ffprobe_records_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let pool = db::open_in_memory().await;
        library_with(&pool, dir.path(), &[("a.mkv", b"junk")]).await;
        let err = probe_pending(&pool, Path::new("/nonexistent/ffprobe"))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("MELETE_FFPROBE"));
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM media_probes")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, 0);
    }

    #[tokio::test]
    async fn a_lossless_streams_bit_depth_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let made = |name: &str, args: &[&str]| {
            let path = dir.path().join(name);
            let status = std::process::Command::new("ffmpeg")
                .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=d=1"])
                .args(args)
                .arg(&path)
                .status()
                .expect("ffmpeg is installed");
            assert!(status.success(), "ffmpeg made {name}");
            path
        };
        let files = [
            (
                made("deep.flac", &["-c:a", "flac", "-sample_fmt", "s32"]),
                Some(24),
            ),
            (
                made(
                    "deep.oga",
                    &["-c:a", "flac", "-sample_fmt", "s32", "-f", "ogg"],
                ),
                Some(24),
            ),
            (
                made("cd.flac", &["-c:a", "flac", "-sample_fmt", "s16"]),
                Some(16),
            ),
            (made("pcm.wav", &["-c:a", "pcm_s24le"]), Some(24)),
            (made("lossy.mp3", &["-c:a", "libmp3lame"]), None),
        ];
        for (path, depth) in files {
            let info = probe(Path::new("ffprobe"), &path).await.unwrap();
            assert_eq!(info.audio[0].bit_depth, depth, "{}", path.display());
        }
        // Probes stored before it was kept still read, with none.
        let old: AudioStream = serde_json::from_str(
            r#"{"index": 0, "codec": "flac", "profile": null, "channels": 2,
                "channel_layout": "stereo", "language": null, "title": null, "default": true}"#,
        )
        .unwrap();
        assert_eq!(old.bit_depth, None);
    }
}
