//! Preflight a copied H.264 or HEVC library rendition and remux only requested cuts.
//! The caller owns authorization, the open reader and the playlist deadline.
use super::*;
use axum::body::Bytes;
use std::fmt::Write;

mod audio;
mod schedule;
mod vision;
use audio::Selection;
pub(crate) use audio::eligible;

const SECOND: i64 = 1_000_000_000;
const MAX_SPAN: i64 = 15 * SECOND;
const MAX_DURATION: f64 = 24.0 * 3600.0;
/// The most one part may hold, which is also the most the helper will make.
const MAX_PART: u64 = 16 * 1024 * 1024;
/// The same for a Dolby Vision part.
const MAX_VISION_PART: u64 = 24 * 1024 * 1024;

fn part_limit(vision: bool) -> u64 {
    if vision { MAX_VISION_PART } else { MAX_PART }
}

pub(crate) struct Plan {
    generation: u64,
    m2ts: Option<&'static str>,
    vision: Option<vision::Signal>,
    video: i64,
    audio: Selection,
    boundaries: Vec<i64>,
    init: Option<Bytes>,
}

pub(crate) async fn prepare(
    program: &Path,
    file: &dyn MediaSource,
    stored: &MediaInfo,
    copy: &crate::transcode::Plan,
) -> Option<Plan> {
    let m2ts = stored.container.as_deref() == Some("mpegts");
    let report = probe_for_copy(program, file, m2ts).await?;
    let info = adapter::decode(&report).ok()?.info;
    let ([video], [expected]) = (info.video.as_slice(), stored.video.as_slice()) else {
        return None;
    };
    let duration = info.duration_seconds?;
    let vision = if let Some(mode) = copy.vision_fallback {
        Some(vision::fallback(video, expected, mode)?)
    } else if copy.dolby_vision {
        Some(vision::signal(video, expected, copy.dual_layer)?)
    } else {
        if expected.dolby_vision.is_some() || video.dolby_vision.is_some() {
            return None;
        }
        None
    };
    let avc_map = copy.fmp4 && video.codec == "h264";
    if video.index != copy.video
        || video.index != expected.index
        || (video.codec == "hevc" && !copy.fmp4)
        || !matches!(video.codec.as_str(), "h264" | "hevc")
        || video.parameter_sets_in_stream_only != expected.parameter_sets_in_stream_only
        || (video.parameter_sets_in_stream_only && vision.is_none())
        || expected.codec != video.codec
        || expected.hdr != video.hdr
        || (vision.is_none() && !matches!(video.hdr.as_deref(), None | Some("HDR10" | "HLG")))
        || (video.hdr.is_some() && video.codec != "hevc")
        || ((copy.fmp4 || m2ts)
            && (video.width != expected.width
                || video.height != expected.height
                || video.pixel_format != expected.pixel_format))
        || info.audio != stored.audio
        || (duration - copy.duration).abs() > 0.001
    {
        return None;
    }
    let audio = Selection::select(copy, &info, &report)?;
    if avc_map
        && (!matches!(audio, Selection::Surround71(_))
            || !matches!(
                report.container,
                pieria_probe::Container::Matroska | pieria_probe::Container::Mp4
            ))
    {
        return None;
    }

    let transport = if m2ts {
        if video.index != 0
            || audio != Selection::Copy(1)
            || info.audio.len() != 1
            || vision.is_some()
        {
            return None;
        }
        Some(schedule::transport(
            &video.codec,
            video.hdr.as_deref(),
            copy.fmp4,
            file.size(),
        )?)
    } else {
        None
    };
    let index = video.index;
    let (boundaries, m2ts) =
        schedule::boundaries(program, file, index, avc_map, transport, duration).await?;
    let limit = if schedule::window(m2ts) {
        schedule::MAX_PART
    } else {
        part_limit(vision.is_some())
    };
    if !fits(&boundaries, file.size(), duration, limit) {
        return None;
    }
    let mut plan = Plan {
        vision,
        generation: 0,
        m2ts,
        video: video.index,
        audio,
        boundaries,
        init: None,
    };
    if copy.fmp4 {
        plan.init = Some(
            plan.checked_map(program, file, avc_map, video.hdr.as_deref(), copy.channels)
                .await?,
        );
    }
    // A quiet opening can convert while a later passage or the end can't, which would stop
    // playback there. Check a distant cut too, under the same deadline.
    if plan.boundaries.len() > 2 && audio.converted_channels().is_some() {
        let last = plan.boundaries.len() - 2;
        plan.segment(program, file, last).await?;
    }
    if schedule::window(plan.m2ts) {
        schedule::check_distant(&plan, program, file).await?;
    }
    Some(plan)
}

async fn probe_for_copy(
    program: &Path,
    file: &dyn MediaSource,
    m2ts: bool,
) -> Option<pieria_probe::Report> {
    // Both transport paths require complete 192-byte packets.
    if m2ts && (file.size() > 64 << 30 || !file.size().is_multiple_of(192)) {
        return None;
    }
    let mut probe = Command::new(program);
    probe.arg("probe-source");
    let data = invoke(probe, file, MAX_REPORT).await.ok()?;
    let report: pieria_probe::Report = serde_json::from_slice(&data).ok()?;
    (m2ts == (report.container == pieria_probe::Container::MpegTs)).then_some(report)
}

async fn keyframes(
    program: &Path,
    file: &dyn MediaSource,
    stream: i64,
    avc_map: bool,
    m2ts: bool,
) -> Option<pieria_probe::KeyframeList> {
    let mut command = Command::new(program);
    command.arg("keyframes-source").arg(stream.to_string());
    if m2ts {
        command.arg("--m2ts-avc");
    } else if avc_map {
        // Cues and sync samples for an open group may need references in the previous
        // group. Only split the independently fetched AVC cuts at IDRs.
        command.arg("--avc-idr");
    }
    let data = invoke(command, file, MAX_REPORT).await.ok()?;
    let list: pieria_probe::KeyframeList = serde_json::from_slice(&data).ok()?;
    if list.schema != pieria_probe::SCHEMA
        || i64::try_from(list.stream).ok()? != stream
        || list.start_ns.unwrap_or(0) != 0
        || (m2ts && list.start_ns != Some(0))
    {
        return None;
    }
    Some(list)
}

fn avc_entry(data: &[u8]) -> bool {
    fn config(mut data: &[u8]) -> Option<&[u8]> {
        for kind in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
            data = vision::child(data, kind)?;
        }
        let mut entries = data.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
        let video = take_box(&mut entries, b"avc1")?.get(78..)?;
        if !entries.is_empty() {
            return None;
        }
        vision::child(video, b"avcC")
    }
    config(data).is_some_and(|v| v.len() >= 7 && v[0] == 1)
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
fn fits(boundaries: &[i64], size: u64, duration: f64, limit: u64) -> bool {
    let longest = boundaries.windows(2).map(|w| w[1] - w[0]).max();
    let seconds = longest.unwrap_or(0) as f64 / 1e9;
    size as f64 / duration * seconds * 1.5 <= limit as f64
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

// Pieria emits short, explicit box lengths. Accept only the known resource
// shape and confirm the requested sequence before handing it to a player.
fn take_box<'a>(bytes: &mut &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let [a, b, c, d, ..] = *bytes.first_chunk::<8>()?;
    let length = u32::from_be_bytes([a, b, c, d]) as usize;
    if length <= 8 || length > bytes.len() || &bytes[4..8] != kind {
        return None;
    }
    let (head, tail) = bytes.split_at(length);
    *bytes = tail;
    Some(&head[8..])
}

fn valid_init(mut data: &[u8]) -> bool {
    take_box(&mut data, b"ftyp").is_some()
        && take_box(&mut data, b"moov").is_some()
        && data.is_empty()
}

fn valid_fragment(mut data: &[u8], seq: u32, require_audio: bool) -> Option<()> {
    take_box(&mut data, b"styp")?;
    let mut moof = take_box(&mut data, b"moof")?;
    let header = take_box(&mut moof, b"mfhd")?;
    if header.len() != 8 || header[..4] != [0; 4] || header[4..] != seq.to_be_bytes() {
        return None;
    }
    take_box(&mut moof, b"traf")?;
    // A second run can carry the selected audio track.
    if require_audio || !moof.is_empty() {
        take_box(&mut moof, b"traf")?;
    }
    if !moof.is_empty() {
        return None;
    }
    take_box(&mut data, b"mdat")?;
    data.is_empty().then_some(())
}

impl Plan {
    async fn checked_map(
        &self,
        program: &Path,
        file: &dyn MediaSource,
        avc_map: bool,
        hdr: Option<&str>,
        channels: i64,
    ) -> Option<Bytes> {
        let mut command = self.command(program, "init-source");
        self.finish(&mut command);
        let init = invoke(command, file, 1024 * 1024).await.ok()?;
        if !valid_init(&init)
            || (avc_map && !avc_entry(&init))
            || (self.m2ts == Some(schedule::HEVC) && !schedule::accepts_map(&init, hdr))
            || self
                .vision
                .is_some_and(|v| !v.accepts(&init) || !vision::has_headers(&init))
        {
            return None;
        }
        if self.m2ts == Some(schedule::HEVC) {
            // Pin the output map to the requested layout, including when an
            // older helper silently describes just two channels.
            audio::transport_map(&init, channels)?;
        }
        Some(Bytes::from(self.audio.verify(init).await?))
    }

    // Pieria requires this flag last, after any boundaries and sequence.
    fn finish(&self, command: &mut Command) {
        if let Some(mode) = self.m2ts {
            command.arg(mode);
        } else if let Some(signal) = self.vision {
            command.arg(signal.flag());
        }
    }

    fn command(&self, program: &Path, name: &str) -> Command {
        let mut command = Command::new(program);
        command
            .arg(name)
            .arg(self.video.to_string())
            .arg(self.audio.argument());
        command
    }

    /// Return the checked initialization map only to its own playlist generation.
    pub(crate) fn initialization(&self, part: &str) -> Option<Bytes> {
        let init = self.init.as_ref()?;
        (part == format!("{}-init.mp4", self.generation)).then(|| init.clone())
    }

    /// Media type shared by all segments in this rendition.
    pub(crate) fn mime(&self) -> &'static str {
        if self.init.is_some() {
            "video/mp4"
        } else {
            "video/mp2t"
        }
    }

    fn suffix(&self) -> &'static str {
        if self.init.is_some() { ".m4s" } else { ".ts" }
    }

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
        let version = if self.init.is_some() { 7 } else { 3 };
        let mut text = format!(
            "#EXTM3U\n#EXT-X-VERSION:{version}\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n"
        );
        if self.init.is_some() {
            let _ = writeln!(text, "#EXT-X-MAP:URI=\"{}-init.mp4\"", self.generation);
        }
        for (i, w) in self.boundaries.windows(2).enumerate() {
            // Each TS muxer restarts its continuity counters.
            if i > 0 && self.init.is_none() {
                text.push_str("#EXT-X-DISCONTINUITY\n");
            }
            let seconds = (w[1] - w[0]) as f64 / 1e9;
            let _ = writeln!(
                text,
                "#EXTINF:{seconds:.6},\n{}-{i}{}",
                self.generation,
                self.suffix()
            );
        }
        text.push_str("#EXT-X-ENDLIST\n");
        text
    }

    pub(crate) fn index(&self, part: &str) -> Option<usize> {
        let (generation, index) = part.strip_suffix(self.suffix())?.split_once('-')?;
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
        let name = if self.init.is_some() {
            "fragment-source"
        } else {
            "segment-source"
        };
        let mut command = self.command(program, name);
        command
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
        let sequence = u32::try_from(index + 1).ok()?;
        if self.init.is_some() {
            command.arg(sequence.to_string());
        }
        self.finish(&mut command);
        let data = tokio::time::timeout(
            Duration::from_secs(15),
            invoke(command, file, part_limit(self.vision.is_some())),
        )
        .await
        .ok()?
        .ok()?;
        if self.init.is_some() {
            valid_fragment(
                &data,
                sequence,
                self.audio.converted_channels().is_some() || self.m2ts == Some(schedule::HEVC),
            )?;
            return Some(data);
        }
        valid(&data).then_some(())?;
        self.audio.verify(data).await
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
            m2ts: None,
            vision: None,
            generation: 7,
            video: 0,
            audio: Selection::Silent,
            boundaries,
            init: None,
        };
        assert_eq!(plan.index("7-1.ts"), Some(1));
        for invalid in ["7-2.ts", "6-1.ts", "1.ts", "7-1.m4s"] {
            assert_eq!(plan.index(invalid), None);
        }
    }

    #[test]
    fn only_the_expected_fragment_can_satisfy_a_request() {
        fn atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let n = u32::try_from(payload.len() + 8).unwrap();
            [&n.to_be_bytes()[..], kind, payload].concat()
        }
        let map = [atom(b"ftyp", b"iso6"), atom(b"moov", b"test")].concat();
        assert!(valid_init(&map));
        assert!(!valid_init(&map[1..]));
        let header = atom(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 4]);
        let frame = atom(b"moof", &[header, atom(b"traf", b"test")].concat());
        let data = [atom(b"styp", b"msdh"), frame, atom(b"mdat", b"video")].concat();
        assert_eq!(valid_fragment(&data, 4, false), Some(()));
        assert!(valid_fragment(&data, 4, true).is_none());
        assert!(valid_fragment(&data, 5, false).is_none());
        assert!(valid_fragment(&data[..data.len() - 1], 4, false).is_none());
        assert!(!valid_init(&data));
        assert!(valid_fragment(&[data, map].concat(), 4, false).is_none());
    }

    #[test]
    fn high_bitrate_uses_the_previous_keyframe_within_budget() {
        let target = fragment_target(80 * 1024 * 1024, 20.);
        assert_eq!(target, 2 * SECOND);
        assert_eq!(
            cuts([0, SECOND, 3 * SECOND, 4 * SECOND].into_iter(), 5., target).unwrap(),
            [0, SECOND, 3 * SECOND, 5 * SECOND]
        );
    }

    #[test]
    fn names_follow_the_link_the_file_and_the_cuts() {
        let plan = |seed: &[u8], boundaries: &[i64]| {
            Plan {
                vision: None,
                generation: 0,
                m2ts: None,
                video: 0,
                audio: Selection::Silent,
                boundaries: boundaries.to_vec(),
                init: None,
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
            (cuts[1] / SECOND, fits(&cuts, size, 60., MAX_PART))
        };
        assert_eq!(parts(8, 2), (6, true));
        assert_eq!(parts(20, 1), (3, true));
        assert_eq!(parts(40, 2), (2, true));
        assert_eq!(parts(40, 5), (5, false));
    }
}
