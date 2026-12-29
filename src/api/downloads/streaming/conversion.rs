//! Explicit conversion of an existing preview. The selector, stream and
//! login checks are shared with direct playback. No public media URLs.
use super::{ApiError, Lease, Origin, Response, Selection, missing, unavailable};
use crate::media_source::{MediaSource, Shared};
use crate::probe::pieria::source::exchange;
use axum::{
    http::{Method, StatusCode, header},
    response::IntoResponse,
};
use pieria_probe::{AudioProfile, Chroma, Codec, Container, Details, Report};
use std::{fmt::Write, path::PathBuf, process::Stdio, time::Duration};
use tokio::{process::Command, sync::Semaphore, time::timeout};

mod job;
mod quality;
#[cfg(test)]
mod timing;
use quality::Quality;

pub(super) fn offer(mut choices: serde_json::Value, hls: bool) -> serde_json::Value {
    let ceiling = Quality::ceiling();
    if hls && ceiling != Quality::Low {
        choices["hls_max_height"] = serde_json::json!(ceiling.height());
    }
    choices
}

const SECOND: u64 = 1_000_000_000;
const STEP: u64 = 4 * SECOND;
static WORK: Semaphore = Semaphore::const_new(1);

pub(super) fn helper() -> Option<PathBuf> {
    std::env::var_os("MELETE_PIERIA_PREVIEW")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(super) struct Request {
    helper: PathBuf,
    part: Option<u64>,
    quality: Quality,
    batch_reads: bool,
}

// Only an ordinary download opened as complete can read ahead. A selection
// pinned to piece verification stays pinned even if Deluge has since finished.
fn batch_reads(origin: &Origin, verified: bool, setting: Option<&str>) -> bool {
    matches!(origin, Origin::Download { .. }) && !verified && setting == Some("1")
}

impl Request {
    pub(super) fn parse(
        request: &axum::extract::Request,
        selection: &Selection,
    ) -> Result<Option<Self>, ApiError> {
        let Some(raw) = request.uri().query() else {
            return Ok(None);
        };
        let Some((value, quality)) = quality::query(raw, Quality::ceiling())? else {
            return Ok(None);
        };
        let helper = helper().ok_or_else(missing)?;
        if request.method() != Method::GET || request.headers().contains_key(header::RANGE) {
            return Err(missing());
        }
        let part = if value == "main" {
            None
        } else {
            Some(
                value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| n.to_string() == value && *n < 3600)
                    .ok_or_else(missing)?,
            )
        };
        Ok(Some(Self {
            helper,
            part,
            quality,
            batch_reads: batch_reads(
                &selection.origin,
                selection.verified,
                std::env::var("MELETE_PIERIA_PREVIEW_BATCH").ok().as_deref(),
            ),
        }))
    }

    pub(super) fn grouped_cut(&self) -> bool {
        self.part.is_some() && self.batch_reads
    }

    pub(super) async fn serve(self, file: Shared, login: &Lease) -> Result<Response, ApiError> {
        let _permit = WORK.try_acquire().map_err(|_| {
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "preview conversion busy")
        })?;
        let reader = Reader { file, login };
        let job = async {
            let report = timeout(Duration::from_secs(10), self.inspect(&reader)).await;
            login.check().await?;
            let clip = self.clip(report.map_err(timed_out)?)?;
            match self.part {
                None => Ok(reply("application/vnd.apple.mpegurl", clip.playlist())),
                Some(n) if n < clip.count() => {
                    let bytes = job::segment(&self.helper, &reader, &clip, n)
                        .await
                        .ok_or_else(unavailable)?;
                    Ok(reply("video/mp2t", bytes))
                }
                Some(_) => Err(missing()),
            }
        };
        // Revoke even a child computing from previously read bytes.
        let revoke = async {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                login.check().await?;
            }
        };
        tokio::select! {
            biased;
            result = revoke => result,
            result = timeout(Duration::from_secs(45), job) => result.map_err(timed_out)?,
        }
    }

    async fn inspect(&self, reader: &Reader<'_>) -> Option<Report> {
        let mut child = command(&self.helper).arg("probe-source").spawn().ok()?;
        let data = exchange(
            reader,
            child.stdin.take()?,
            child.stdout.take()?,
            1024 * 1024,
        )
        .await
        .ok()?;
        if !child.wait().await.ok()?.success() {
            return None;
        }
        serde_json::from_slice(&data).ok()
    }

    fn clip(&self, report: Option<Report>) -> Result<Clip, ApiError> {
        let report = report
            .filter(|r| r.schema == pieria_probe::SCHEMA)
            .ok_or_else(unavailable)?;
        Clip::supported(report, self.quality, self.batch_reads).ok_or_else(|| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "preview conversion does not support this file",
            )
        })
    }
}

fn timed_out(_: tokio::time::error::Elapsed) -> ApiError {
    ApiError::new(StatusCode::GATEWAY_TIMEOUT, "preview conversion timed out")
}

fn command(helper: &std::path::Path) -> Command {
    let mut cmd = Command::new(helper);
    cmd.env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

struct Reader<'a> {
    file: Shared,
    login: &'a Lease,
}

impl MediaSource for Reader<'_> {
    fn size(&self) -> u64 {
        self.file.size()
    }
    fn read_at(
        &self,
        offset: u64,
        length: usize,
    ) -> futures_util::future::BoxFuture<'_, std::io::Result<Vec<u8>>> {
        Box::pin(async move {
            self.login
                .check()
                .await
                .map_err(|_| std::io::ErrorKind::PermissionDenied)?;
            let data = self.file.read_at(offset, length).await?;
            self.login
                .check()
                .await
                .map_err(|_| std::io::ErrorKind::PermissionDenied)?;
            Ok(data)
        })
    }
}

fn reply(mime: &'static str, body: impl IntoResponse) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Audio {
    None,
    Copy,
    BatchedCopy,
}

struct Clip {
    duration: u64,
    audio: Audio,
    scale: Option<[u32; 2]>,
    quality: Quality,
}

impl Clip {
    fn supported(r: Report, quality: Quality, batch_reads: bool) -> Option<Self> {
        let movie = r.duration_ns?;
        if r.container != Container::Mp4
            || r.start_ns != Some(0)
            || !(SECOND..=14400 * SECOND).contains(&movie)
        {
            return None;
        }
        let (first, rest) = r.streams.split_first()?;
        let Details::Video(v) = &first.details else {
            return None;
        };
        // The last cut ends on the picture clock. Rounding or a final
        // audio packet can carry the movie across a four-second boundary.
        let duration = first.duration_ns?;
        let tail = movie.checked_sub(duration)?;
        if first.index != 0
            || !matches!(first.codec, Codec::H264 | Codec::Hevc)
            || duration < SECOND
            || v.dolby_vision.is_some()
            || v.hdr.is_some()
            || v.hdr10_plus
            || !matches!(v.bit_depth, Some(8 | 10))
            || v.chroma != Some(Chroma::Yuv420)
        {
            return None;
        }
        let size = quality.size(v.width, v.height)?;
        let audio = match rest {
            [] if tail <= SECOND / 1000 => Audio::None,
            [track] if track.codec == Codec::Aac && track.index == 1 => {
                let Details::Audio(a) = &track.details else {
                    return None;
                };
                let rate = a.sample_rate?;
                if !matches!(a.channels, Some(1 | 2))
                    || a.profile != Some(AudioProfile::AacLc)
                    || !matches!(rate, 32000 | 44100 | 48000)
                    || (tail != 0
                        && (track.duration_ns != Some(movie)
                            || tail > 1024 * SECOND / u64::from(rate)))
                {
                    return None;
                }
                if batch_reads {
                    Audio::BatchedCopy
                } else {
                    Audio::Copy
                }
            }
            _ => return None,
        };
        Some(Self {
            duration,
            audio,
            scale: (size != [v.width, v.height]).then_some(size),
            quality,
        })
    }

    // Fold the short tail into the last cut, so every start has a picture.
    fn count(&self) -> u64 {
        (self.duration / STEP).max(1)
    }
    fn playlist(&self) -> String {
        let mut list = String::from(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:8\n#EXT-X-PLAYLIST-TYPE:VOD\n",
        );
        for n in 0..self.count() {
            if n != 0 {
                list.push_str("#EXT-X-DISCONTINUITY\n");
            }
            let end = if n + 1 == self.count() {
                self.duration
            } else {
                (n + 1) * STEP
            };
            let seconds = (end - n * STEP) as f64 / SECOND as f64;
            let _ = write!(
                list,
                "#EXTINF:{seconds:.6},\n?convert={n}{}\n",
                self.quality.suffix()
            );
        }
        list.push_str("#EXT-X-ENDLIST\n");
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_completed_downloads_can_opt_into_larger_reads() {
        let download = Origin::Download { id: 1, added: 1 };
        let temporary = Origin::Stream(String::new());
        for setting in [None, Some(""), Some("true"), Some("1 "), Some("256")] {
            assert!(!batch_reads(&download, false, setting));
        }
        assert!(batch_reads(&download, false, Some("1")));
        assert!(!batch_reads(&download, true, Some("1")));
        for verified in [false, true] {
            assert!(!batch_reads(&temporary, verified, Some("1")));
        }
    }

    #[test]
    fn each_segment_keeps_its_selected_quality() {
        let clip = Clip {
            duration: 13 * SECOND,
            audio: Audio::None,
            scale: None,
            quality: Quality::Hd,
        };
        let list = clip.playlist();
        let urls: Vec<_> = list.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(
            urls,
            [
                "?convert=0&height=720",
                "?convert=1&height=720",
                "?convert=2&height=720"
            ]
        );
    }
    #[test]
    fn cuts_are_bounded_and_query_only() {
        for (duration, count) in [(1, 1), (4, 1), (7, 1), (8, 2), (13, 3), (14400, 3600)] {
            let clip = Clip {
                duration: duration * SECOND,
                audio: Audio::Copy,
                scale: None,
                quality: Quality::Low,
            };
            let playlist = clip.playlist();
            let parts: Vec<_> = playlist.lines().filter(|l| !l.starts_with('#')).collect();
            assert_eq!(parts.len(), count);
            assert_eq!(playlist.matches("#EXT-X-DISCONTINUITY").count(), count - 1);
            for (n, part) in parts.iter().enumerate() {
                assert_eq!(*part, format!("?convert={n}"));
            }
        }
    }
}
