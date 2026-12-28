//! Keep proposed long-transport boundaries separate from verified keyframes.
//! Each requested interval has to pass the helper's window checks.
use super::*;

const WINDOW: &str = "--m2ts-window";
pub(super) const HEVC: &str = "--m2ts-hevc-window";

pub(super) fn window(mode: Option<&str>) -> bool {
    matches!(mode, Some(WINDOW | HEVC))
}

pub(super) fn transport(
    codec: &str,
    hdr: Option<&str>,
    fmp4: bool,
    size: u64,
) -> Option<&'static str> {
    match (codec, hdr, fmp4) {
        ("h264", None, false) if size <= MAX_PART => Some("--m2ts-avc"),
        ("h264", None, false) => Some(WINDOW),
        ("hevc", None | Some("HDR10" | "HLG"), true) if size > MAX_PART => Some(HEVC),
        _ => None,
    }
}

pub(super) fn accepts_map(map: &[u8], hdr: Option<&str>) -> bool {
    fn colour(mut data: &[u8]) -> Option<u8> {
        for kind in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
            data = vision::child(data, kind)?;
        }
        let mut entries = data.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
        let mut boxes = take_box(&mut entries, b"hvc1")?.get(78..)?;
        if !entries.is_empty() {
            return None;
        }
        let mut transfer = None;
        let mut config = false;
        let (mut mastering, mut light) = (false, false);
        while !boxes.is_empty() {
            let kind = boxes.get(4..8)?.try_into().ok()?;
            let body = take_box(&mut boxes, kind)?;
            match kind {
                b"hvcC" if !config => config = true,
                b"colr" if transfer.is_none() => {
                    let [b'n', b'c', b'l', b'x', 0, p, 0, t, 0, m, 0] = body else {
                        return None;
                    };
                    if p != m || !matches!((*p, *t), (1, 1) | (9, 16 | 18)) {
                        return None;
                    }
                    transfer = Some(*t)
                }
                b"mdcv" if !mastering && body.len() == 24 => mastering = true,
                b"clli" if !light && body.len() == 4 => light = true,
                _ => return None,
            }
        }
        transfer.filter(|&t| t == 16 || !(mastering || light))
    }
    vision::has_headers(map)
        && matches!(
            (hdr, colour(map)),
            (None, Some(1)) | (Some("HDR10"), Some(16)) | (Some("HLG"), Some(18))
        )
}

/// The most of the file the helper reads for one cut, so the most one part may come from.
pub(super) const MAX_PART: u64 = 12 * 1024 * 1024;

#[derive(serde::Deserialize)]
struct Schedule {
    schema: u32,
    starts_ns: Vec<i64>,
    end_ns: i64,
}

impl Schedule {
    fn boundaries(self, duration: f64, target: i64) -> Option<Vec<i64>> {
        self.validate(duration)?;
        cuts(self.starts_ns.into_iter(), self.end_ns as f64 / 1e9, target).ok()
    }

    fn groups(mut self, duration: f64) -> Option<Vec<i64>> {
        self.validate(duration)?;
        *self.starts_ns.first_mut()? = 0;
        self.starts_ns.push(self.end_ns);
        Some(self.starts_ns)
    }

    fn validate(&self, duration: f64) -> Option<()> {
        if self.schema != 1
            || !(2..=32768).contains(&self.starts_ns.len())
            || self
                .starts_ns
                .iter()
                .any(|&t| !(0..self.end_ns).contains(&t))
        {
            return None;
        }
        // The adapter caps library duration at the video track. The
        // schedule also includes up to one AAC frame of audio lead-in.
        let lead = self.starts_ns[0];
        if !(0..=21_333_334).contains(&lead)
            || (self.end_ns - lead).abs_diff((duration * 1e9).round() as i64) > 1_000_000
        {
            return None;
        }
        let period = self.starts_ns[1] - lead;
        if !(SECOND / 4..=12 * SECOND).contains(&period) {
            return None;
        }
        let uniform = self
            .starts_ns
            .windows(2)
            .all(|pair| (pair[1] - pair[0]).abs_diff(period) <= 1)
            && self.end_ns - self.starts_ns.last()? <= period + 1;
        if !uniform
            && !self.fractional_clock(lead, period, 15015)
            && !self.fractional_clock(lead, period, 6006)
        {
            return None;
        }
        Some(())
    }

    // An odd group length at 24000/1001 or 60000/1001 fps can change the interval
    // by one tick. Check every point against the same original phase.
    fn fractional_clock(&self, lead: i64, period: i64, quarters: i64) -> bool {
        // The caller bounds period to 12 s, lead to one audio frame and
        // the schedule to 32768 entries.
        let frame = quarters * SECOND;
        let frames = (period * 360000 + frame / 2) / frame;
        let origin = (lead * 9 + 99999) / 100000;
        let stamp = |i: i64| {
            let ticks = (i * frames * quarters + 2) / 4;
            (origin + ticks) * 100000 / 9
        };
        self.starts_ns
            .iter()
            .enumerate()
            .all(|(i, &time)| time == stamp(i as i64))
            && self.end_ns <= stamp(self.starts_ns.len() as i64)
    }
}

pub(super) async fn boundaries(
    program: &Path,
    file: &dyn MediaSource,
    stream: i64,
    avc_map: bool,
    transport: Option<&'static str>,
    duration: f64,
) -> Option<(Vec<i64>, Option<&'static str>)> {
    if let Some(mode @ (WINDOW | HEVC)) = transport {
        let mut command = Command::new(program);
        command.args(["schedule-source", "0", "1", mode]);
        let data = invoke(command, file, 1024 * 1024).await.ok()?;
        let list: Schedule = serde_json::from_slice(&data).ok()?;
        // Leave headroom for the seek lead, table repeats and variable bitrate.
        let target = fragment_target(file.size() * 4 / 3, duration);
        // The hvc1 writer takes exactly one closed group per fragment,
        // including a short final group. Never join its tail to the previous IDR.
        let parts = if mode == HEVC {
            list.groups(duration)?
        } else {
            list.boundaries(duration, target)?
        };
        return Some((parts, transport));
    }
    let list = keyframes(program, file, stream, avc_map, transport.is_some()).await?;
    let target = fragment_target(file.size(), duration);
    let parts = cuts(list.keyframes.iter().map(|k| k.pts_ns), duration, target).ok()?;
    Some((parts, transport))
}

// The normal preflight also checks the first cut. Reuse its overall deadline
// to reject schedules that already fail near the middle or end of the movie.
pub(super) async fn check_distant(
    plan: &Plan,
    program: &Path,
    file: &dyn MediaSource,
) -> Option<()> {
    let last = plan.boundaries.len().checked_sub(2)?;
    if last > 1 {
        plan.segment(program, file, last / 2).await?;
    }
    if last > 0 {
        plan.segment(program, file, last).await?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m2ts_map_needs_one_matching_colour_signal_and_no_extra_layer() {
        fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat()
        }
        let map = |code: u8, transfer: u8, extra: &[u8]| {
            let colour = atom(
                b"colr",
                &[110, 99, 108, 120, 0, code, 0, transfer, 0, code, 0],
            );
            let mut config = vec![0; 22];
            config.push(3);
            for kind in [32, 33, 34] {
                config.extend_from_slice(&[kind, 0, 1, 0, 2, kind << 1, 1]);
            }
            let description =
                [vec![0; 78], atom(b"hvcC", &config), colour, extra.to_vec()].concat();
            let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], atom(b"hvc1", &description)].concat();
            for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                data = atom(kind, &data);
            }
            data
        };
        let light = atom(b"clli", &[3, 232, 1, 144]);
        assert!(accepts_map(&map(9, 16, &light), Some("HDR10")));
        assert!(accepts_map(&map(9, 18, &[]), Some("HLG")));
        assert!(accepts_map(&map(1, 1, &[]), None));
        assert!(!accepts_map(&map(9, 16, &[]), Some("HLG")));
        assert!(!accepts_map(&map(1, 1, &light), None));
        assert!(!accepts_map(&map(9, 16, &light.repeat(2)), Some("HDR10")));
        for kind in [b"dvcC", b"dvvC", b"colr", b"hvcC"] {
            assert!(!accepts_map(&map(9, 16, &atom(kind, &[1])), Some("HDR10")));
        }
    }

    #[test]
    fn m2ts_hevc_requires_a_window_and_keeps_the_short_tail_separate() {
        for hdr in ["HDR10", "HLG"] {
            assert_eq!(
                transport("hevc", Some(hdr), true, MAX_PART + 192),
                Some(HEVC)
            );
            assert_eq!(transport("hevc", Some(hdr), false, MAX_PART + 192), None);
            assert_eq!(transport("hevc", Some(hdr), true, MAX_PART), None);
        }
        assert_eq!(transport("hevc", None, true, MAX_PART + 192), Some(HEVC));
        for hdr in [Some("Dolby Vision"), Some("HDR10+")] {
            assert_eq!(transport("hevc", hdr, true, MAX_PART + 192), None);
        }
        let lead = 21_333_333;
        let t = vec![lead, lead + 2 * SECOND, lead + 4 * SECOND];
        let end_ns = lead + 4 * SECOND + 125_000_000;
        let s = Schedule {
            schema: 1,
            starts_ns: t,
            end_ns,
        };
        assert_eq!(
            s.groups(4.125),
            Some(vec![0, lead + 2 * SECOND, lead + 4 * SECOND, end_ns])
        );
    }

    #[test]
    fn provisional_cadence_must_be_bounded_and_match_the_authorized_duration() {
        let schedule = |times: Vec<i64>| Schedule {
            schema: 1,
            starts_ns: times,
            end_ns: 10 * SECOND,
        };
        let lead = 21_333_333;
        let shifted = Schedule {
            schema: 1,
            starts_ns: vec![lead, lead + 5 * SECOND],
            end_ns: lead + 10 * SECOND,
        };
        assert_eq!(
            shifted.boundaries(10.0, 6 * SECOND),
            Some(vec![0, lead + 10 * SECOND])
        );
        let valid = vec![0, 2 * SECOND, 4 * SECOND, 6 * SECOND, 8 * SECOND];
        assert!(
            schedule(valid.clone())
                .boundaries(9.9, 6 * SECOND)
                .is_none()
        );
        assert!(schedule(valid).boundaries(10.0, 6 * SECOND).is_some());
        for times in [
            vec![],
            vec![0],
            vec![0, 0],
            vec![i64::MIN, i64::MAX],
            vec![0, 2 * SECOND],
            vec![0, 2 * SECOND, 5 * SECOND, 8 * SECOND],
        ] {
            assert!(schedule(times).boundaries(10.0, 6 * SECOND).is_none());
        }
    }

    #[test]
    fn fractional_movie_keeps_the_original_phase_across_odd_sized_groups() {
        // 47-frame groups, with one AAC frame of lead-in.
        let at = |i: i64| (1920 + (i * 47 * 15015 + 2) / 4) * 100000 / 9;
        let sample = || Schedule {
            schema: 1,
            starts_ns: (0..2048).map(at).collect(),
            end_ns: at(2048),
        };
        let duration = (at(2048) - at(0)) as f64 / 1e9;
        let cuts = sample().boundaries(duration, SECOND).unwrap();
        assert_eq!(cuts[1701], at(1701));
        for offset in [1, 11111, -11111] {
            let mut changed = sample();
            changed.starts_ns[1701] += offset;
            assert!(changed.boundaries(duration, SECOND).is_none());
        }
        let mut over = sample();
        over.end_ns += 1;
        assert!(over.boundaries(duration, SECOND).is_none());
    }

    #[test]
    fn half_tick_schedules_check_every_boundary_for_both_video_codecs() {
        // 119 pictures at 60000/1001 fps. Round the absolute distance
        // from the first picture only once, even across a distant seek.
        let at = |i: i64| (1920 + (i * 119 * 3003 + 1) / 2) * 100000 / 9;
        let sample = || Schedule {
            schema: 1,
            starts_ns: (0..2048).map(at).collect(),
            end_ns: at(2048),
        };
        let duration = (at(2048) - at(0)) as f64 / 1e9;
        assert_eq!(sample().groups(duration).unwrap()[1701], at(1701));
        assert_eq!(
            sample().boundaries(duration, SECOND).unwrap()[1701],
            at(1701)
        );
        for offset in [1, -1, 11111, -11111] {
            let mut changed = sample();
            changed.starts_ns[1701] += offset;
            assert!(changed.groups(duration).is_none());
        }
        let mut over = sample();
        over.end_ns += 1;
        assert!(over.groups(duration).is_none());
        assert!(sample().groups(duration + 0.01).is_none());
    }
}
