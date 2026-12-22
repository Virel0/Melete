//! Preflight one H.264 library rendition and remux only requested cuts.
//! The caller owns authorization, the open reader and the playlist deadline.
use super::*;
use std::fmt::Write;

const SECOND: i64 = 1_000_000_000;
const MAX_SPAN: i64 = 15 * SECOND;
const MAX_DURATION: f64 = 24.0 * 3600.0;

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
    let boundaries = cuts(list.keyframes.iter().map(|k| k.pts_ns), duration).ok()?;
    Some(Plan {
        generation: getrandom::u64().ok()?,
        video: video.index,
        audio: copy.audio,
        boundaries,
    })
}

fn cuts(mut frames: impl Iterator<Item = i64>, duration: f64) -> Result<Vec<i64>, Failure> {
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
    for pts in frames {
        if pts <= prev || pts >= end {
            return Err(Failure::Invalid);
        }
        prev = pts;
        if pts - last >= 6 * SECOND && end - pts >= SECOND / 2 {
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
        let data = tokio::time::timeout(
            Duration::from_secs(15),
            invoke(command, file, 16 * 1024 * 1024),
        )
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
        let cuts_at = |points: &[i64]| cuts(points.iter().copied(), 20.);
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
}
