//! Keep proposed long-transport boundaries separate from verified keyframes.
//! Each requested interval has to pass the helper's window checks.
use super::*;

pub(super) const WINDOW: &str = "--m2ts-window";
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
        if !uniform && !self.film_clock(lead, period) {
            return None;
        }
        cuts(self.starts_ns.into_iter(), self.end_ns as f64 / 1e9, target).ok()
    }

    // An odd number of 24000/1001 fps pictures can change the interval
    // by one tick. Check every point against the same original phase.
    fn film_clock(&self, lead: i64, period: i64) -> bool {
        // The caller bounds period to 12 s, lead to one audio frame and
        // the schedule to 32768 entries.
        let frames = (period * 24000 + 1001 * SECOND / 2) / (1001 * SECOND);
        let origin = (lead * 9 + 99999) / 100000;
        let stamp = |i: i64| {
            let ticks = (i * frames * 15015 + 2) / 4;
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
    m2ts: bool,
    duration: f64,
) -> Option<(Vec<i64>, Option<&'static str>)> {
    if m2ts && file.size() > 12 * 1024 * 1024 {
        let mut command = Command::new(program);
        command.args(["schedule-source", "0", "1", WINDOW]);
        let data = invoke(command, file, 1024 * 1024).await.ok()?;
        let list: Schedule = serde_json::from_slice(&data).ok()?;
        // Leave headroom for the seek lead, table repeats and variable bitrate.
        let target = fragment_target(file.size() * 4 / 3, duration);
        return Some((list.boundaries(duration, target)?, Some(WINDOW)));
    }
    let list = keyframes(program, file, stream, avc_map, m2ts).await?;
    let target = fragment_target(file.size(), duration);
    let parts = cuts(list.keyframes.iter().map(|k| k.pts_ns), duration, target).ok()?;
    Some((parts, m2ts.then_some("--m2ts-avc")))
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
}
