//! Preflight one H.264 library rendition and remux only requested cuts.
//! The caller owns authorization, the open reader and the playlist deadline.
use super::*;
use std::fmt::Write;

const SECOND: i64 = 1_000_000_000;
const MAX_SPAN: i64 = 15 * SECOND;
const MAX_DURATION: f64 = 24.0 * 3600.0;
/// The most one part may hold, which is also the most the helper will make.
const MAX_PART: u64 = 16 * 1024 * 1024;

pub(crate) struct Plan {
    generation: u64,
    video: i64,
    audio: Option<i64>,
    boundaries: Vec<i64>,
}

pub(crate) async fn prepare(
    program: &Path,
    file: &dyn MediaSource,
    stored: &MediaInfo,
    copy: &crate::transcode::Plan,
) -> Option<Plan> {
    let mut probe = Command::new(program);
    probe.arg("probe-source");
    let data = invoke(probe, file, MAX_REPORT).await.ok()?;
    let report = serde_json::from_slice(&data).ok()?;
    let info = adapter::decode(&report).ok()?.info;
    let ([video], [expected]) = (info.video.as_slice(), stored.video.as_slice()) else {
        return None;
    };
    let duration = info.duration_seconds?;
    if video.index != copy.video
        || video.index != expected.index
        || video.codec != "h264"
        || expected.codec != video.codec
        || video.hdr.is_some()
        || expected.hdr.is_some()
        || video.dolby_vision.is_some()
        || info.audio != stored.audio
        || (duration - copy.duration).abs() > 0.001
    {
        return None;
    }
    match copy.audio {
        Some(index) => {
            info.audio
                .iter()
                .find(|a| a.index == index && a.codec == "aac")?;
        }
        None if !info.audio.is_empty() => return None,
        None => {}
    }

    let mut command = Command::new(program);
    command.arg("keyframes-source").arg(video.index.to_string());
    let data = invoke(command, file, MAX_REPORT).await.ok()?;
    let list: pieria_probe::KeyframeList = serde_json::from_slice(&data).ok()?;
    if list.schema != pieria_probe::SCHEMA
        || i64::try_from(list.stream).ok()? != video.index
        || list.start_ns.unwrap_or(0) != 0
    {
        return None;
    }
    let target = fragment_target(file.size(), duration);
    let boundaries = cuts(list.keyframes.iter().map(|k| k.pts_ns), duration, target).ok()?;
    if !fits(&boundaries, file.size(), duration) {
        return None;
    }
    Some(Plan {
        generation: 0,
        video: video.index,
        audio: copy.audio,
        boundaries,
    })
}

// Aim for 8 MiB with room for bitrate spikes and keyframe alignment.
// The hard byte limits still apply even when one GOP exceeds the target.
fn fragment_target(size: u64, duration: f64) -> i64 {
    ((8.0 * 1024.0 * 1024.0 * duration * 1e9 / size.max(1) as f64) as i64)
        .clamp(SECOND / 2, 6 * SECOND)
}

/// Whether every part is likely to stay under the limit, if none runs at more than one and a half
/// times the file's average rate. FFmpeg serves the rest: a part that's too big would stop playback
/// halfway through a film.
fn fits(boundaries: &[i64], size: u64, duration: f64) -> bool {
    let longest = boundaries.windows(2).map(|w| w[1] - w[0]).max();
    let seconds = longest.unwrap_or(0) as f64 / 1e9;
    size as f64 / duration * seconds * 1.5 <= MAX_PART as f64
}

fn cuts(
    mut frames: impl Iterator<Item = i64>,
    duration: f64,
    target: i64,
) -> Result<Vec<i64>, Failure> {
    let first = frames.next().ok_or(Failure::Unsupported)?;
    // Preserve short audio lead-in (e.g. 23 ms of AAC priming). Subsequent
    // cuts use absolute timestamps, so never shift the keyframe index.
    if !(0..=SECOND / 2).contains(&first)
        || !duration.is_finite()
        || !(0.001..=MAX_DURATION).contains(&duration)
    {
        return Err(Failure::Unsupported);
    }
    let end = (duration * 1e9).round() as i64;
    if first >= end {
        return Err(Failure::Invalid);
    }
    let mut starts = vec![0];
    let mut last = 0;
    let mut prev = first;
    let mut frames = frames.peekable();
    while let Some(pts) = frames.next() {
        if pts <= prev || pts >= end {
            return Err(Failure::Invalid);
        }
        prev = pts;
        // On a high bitrate file prefer the last keyframe within the estimated
        // budget. Waiting for the following one can almost double the bytes.
        // Always permit a single group, subject to the hard span and byte caps.
        let near_budget =
            target < 6 * SECOND && frames.peek().copied().unwrap_or(end) > last + target;
        if (pts - last >= target || near_budget) && end - pts >= SECOND / 2 {
            if pts - last > MAX_SPAN {
                return Err(Failure::Unsupported);
            }
            starts.push(pts);
            last = pts;
        }
    }
    if end - last > MAX_SPAN {
        return Err(Failure::Unsupported);
    }
    starts.push(end);
    Ok(starts)
}

impl Plan {
    /// Names the parts after `seed` and the cuts themselves. The same link, file and cuts always
    /// give the same names, so a plan that was dropped can be made again for a paused player,
    /// and a part from any other plan is never taken for one of these.
    pub(crate) fn named(mut self, seed: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update((seed.len() as u64).to_be_bytes());
        hash.update(seed);
        hash.update(self.video.to_be_bytes());
        for cut in &self.boundaries {
            hash.update(cut.to_be_bytes());
        }
        let digest = hash.finalize();
        self.generation = u64::from_be_bytes(*digest.first_chunk().expect("32 bytes"));
        self
    }

    pub(crate) fn playlist(&self) -> String {
        let longest = self
            .boundaries
            .windows(2)
            .map(|w| w[1] - w[0])
            .max()
            .unwrap_or_default();
        let target = (longest + SECOND - 1) / SECOND;
        let mut text = format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n"
        );
        for (i, w) in self.boundaries.windows(2).enumerate() {
            // Each TS muxer restarts its continuity counters.
            if i > 0 {
                text.push_str("#EXT-X-DISCONTINUITY\n");
            }
            let seconds = (w[1] - w[0]) as f64 / 1e9;
            let _ = writeln!(text, "#EXTINF:{seconds:.6},\n{}-{i}.ts", self.generation);
        }
        text.push_str("#EXT-X-ENDLIST\n");
        text
    }

    pub(crate) fn index(&self, part: &str) -> Option<usize> {
        let (generation, index) = part.strip_suffix(".ts")?.split_once('-')?;
        let n = index.parse::<usize>().ok()?;
        (generation.parse::<u64>().ok()? == self.generation && n < self.boundaries.len() - 1)
            .then_some(n)
    }

    pub(crate) async fn segment(
        &self,
        program: &Path,
        file: &dyn MediaSource,
        index: usize,
    ) -> Option<Vec<u8>> {
        let start = self.boundaries.get(index)?;
        let end = self.boundaries.get(index + 1)?;
        let mut command = Command::new(program);
        command
            .arg("segment-source")
            .arg(self.video.to_string())
            .arg(
                self.audio
                    .map_or_else(|| "none".to_owned(), |a| a.to_string()),
            )
            .arg(if index == 0 {
                "first".into()
            } else {
                start.to_string()
            })
            .arg(if index + 2 == self.boundaries.len() {
                "end".into()
            } else {
                end.to_string()
            });
        let data = tokio::time::timeout(Duration::from_secs(15), invoke(command, file, MAX_PART))
            .await
            .ok()?
            .ok()?;
        valid(&data).then_some(data)
    }
}

fn valid(bytes: &[u8]) -> bool {
    let (packets, tail) = bytes.as_chunks::<188>();
    !packets.is_empty() && tail.is_empty() && packets.iter().all(|p| p[0] == 0x47)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_transport_packets() {
        assert!(valid(&[0x47; 376]));
        assert!(!valid(&[]));
        assert!(!valid(&[0x47; 189]));
        let mut data = [0x47; 376];
        data[188] = 0;
        assert!(!valid(&data));
    }

    #[test]
    fn reject_bad_indexes_and_keep_absolute_cuts() {
        let cuts_at = |points: &[i64]| cuts(points.iter().copied(), 20., 6 * SECOND);
        let boundaries = cuts_at(&[23_000_000, 10 * SECOND]).unwrap();
        assert_eq!(boundaries, [0, 10 * SECOND, 20 * SECOND]);
        for bad in [
            &[][..],
            &[0],
            &[SECOND, 10 * SECOND],
            &[0, 10 * SECOND, 10 * SECOND],
            &[0, i64::MAX],
        ] {
            assert!(cuts_at(bad).is_err());
        }
        let plan = Plan {
            generation: 7,
            video: 0,
            audio: None,
            boundaries,
        };
        assert_eq!(plan.index("7-1.ts"), Some(1));
        for invalid in ["7-2.ts", "6-1.ts", "1.ts", "7-1.m4s"] {
            assert_eq!(plan.index(invalid), None);
        }
    }

    #[test]
    fn names_follow_the_link_the_file_and_the_cuts() {
        let plan = |seed: &[u8], boundaries: &[i64]| {
            Plan {
                generation: 0,
                video: 0,
                audio: None,
                boundaries: boundaries.to_vec(),
            }
            .named(seed)
            .generation
        };
        let first = plan(b"link", &[0, 10]);
        assert_eq!(first, plan(b"link", &[0, 10]));
        assert_ne!(first, plan(b"other", &[0, 10]));
        assert_ne!(first, plan(b"link", &[0, 11]));
    }

    #[test]
    fn heavy_files_get_shorter_parts_or_none() {
        let megabits = |rate: u64| rate * 1_000_000 / 8 * 60;
        let parts = |rate: u64, gop: i64| {
            let size = megabits(rate);
            let frames = (0..60 / gop).map(|n| n * gop * SECOND);
            let cuts = cuts(frames, 60., fragment_target(size, 60.)).unwrap();
            (cuts[1] / SECOND, fits(&cuts, size, 60.))
        };
        assert_eq!(parts(8, 2), (6, true));
        assert_eq!(parts(20, 1), (3, true));
        assert_eq!(parts(40, 2), (2, true));
        assert_eq!(parts(40, 5), (5, false));
    }
}
