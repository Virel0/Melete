use super::*;

/// A small, fixed pseudo-random sequence, so every run sees the same lines.
struct Dice(u64);

impl Dice {
    /// A number from 0 to 1.
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        #[allow(clippy::cast_precision_loss)]
        let r = (self.0 % 1_000_000) as f64 / 1_000_000.0;
        r
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.roll()
    }
}

/// An episode's worth of dialogue: about 300 lines over 22 minutes, 1.5 to 8 seconds apart.
pub(crate) fn dialogue(seed: u64) -> Vec<(f64, f64)> {
    let mut dice = Dice(seed);
    let mut at = 5.0;
    let mut lines = Vec::new();
    while at < 22.0 * 60.0 {
        let length = dice.between(1.0, 3.5);
        lines.push((at, at + length));
        at += length + dice.between(0.3, 4.5);
    }
    lines
}

/// The video's own subtitles for the same lines: moved by `offset(start)`, each start a little
/// off, a tenth of the lines missing and a tenth more of their own.
fn subtitles_of(lines: &[(f64, f64)], offset: impl Fn(f64) -> f64, seed: u64) -> Vec<(f64, f64)> {
    let mut dice = Dice(seed);
    let mut cues = Vec::new();
    for &(start, end) in lines {
        let roll = dice.roll();
        let o = offset(start) + dice.between(-0.15, 0.15);
        if roll < 0.1 {
            continue;
        }
        cues.push((start + o, end + o));
        if roll > 0.9 {
            cues.push((end + o + 0.2, end + o + 1.0));
        }
    }
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    cues
}

/// Where speech is heard for the same lines, moved by `offset`: the lines, a little off and
/// widened, joined where less than a second apart.
fn speech_of(lines: &[(f64, f64)], offset: f64, seed: u64) -> Vec<(f64, f64)> {
    let mut dice = Dice(seed);
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for &(start, end) in lines {
        let (s, e) = (
            start + offset + dice.between(-0.3, 0.1),
            end + offset + dice.between(-0.1, 0.3),
        );
        match spans.last_mut() {
            Some(last) if s - last.1 < 1.0 => last.1 = last.1.max(e),
            _ => spans.push((s, e)),
        }
    }
    spans
}

const LENGTH: Option<f64> = Some(24.0 * 60.0);

#[test]
fn a_moved_copy_of_the_same_lines_fits_by_one_offset() {
    let lines = dialogue(7);
    let cues = subtitles_of(&lines, |_| 3.7, 11);
    let fitted = super::fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap();
    assert_eq!(fitted.pieces.len(), 1, "{fitted:?}");
    assert!((fitted.pieces[0].offset - 3.7).abs() < 0.1, "{fitted:?}");
    assert!(fitted.matched * 100 >= fitted.lines * 85, "{fitted:?}");
    // And the other way, earlier, for a script whose first line comes a minute in.
    let lines: Vec<(f64, f64)> = lines.iter().map(|(s, e)| (s + 60.0, e + 60.0)).collect();
    let cues = subtitles_of(&lines, |_| -42.25, 12);
    let fitted = super::fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap();
    assert!((fitted.pieces[0].offset + 42.25).abs() < 0.1, "{fitted:?}");
}

#[test]
fn a_longer_intro_in_the_video_fits_in_two_pieces() {
    let lines = dialogue(21);
    // The video's intro runs 30 seconds longer, after the cold open (the first 90 seconds).
    let cues = subtitles_of(&lines, |t| if t < 90.0 { 1.0 } else { 31.0 }, 22);
    let fitted = super::fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap();
    assert_eq!(fitted.pieces.len(), 2, "{fitted:?}");
    assert!((fitted.pieces[0].offset - 1.0).abs() < 0.1, "{fitted:?}");
    assert!((fitted.pieces[1].offset - 31.0).abs() < 0.1, "{fitted:?}");
    assert!((fitted.pieces[1].from - 90.0).abs() < 8.0, "{fitted:?}");
    assert!((fitted.offset_at(10.0) - 1.0).abs() < 0.1);
    assert!((fitted.offset_at(600.0) - 31.0).abs() < 0.1);
    // A scene cut from the video, as well: three pieces.
    let cues = subtitles_of(
        &lines,
        |t| match t {
            t if t < 90.0 => 1.0,
            t if t < 700.0 => 31.0,
            _ => 11.0,
        },
        23,
    );
    let fitted = super::fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap();
    assert_eq!(fitted.pieces.len(), 3, "{fitted:?}");
    assert!((fitted.pieces[2].offset - 11.0).abs() < 0.1, "{fitted:?}");
}

#[test]
fn another_episodes_subtitles_dont_fit() {
    let lines = dialogue(31);
    let other = subtitles_of(&dialogue(32), |_| 0.0, 33);
    let why = fit(&lines, &Reference::Subtitles(other), LENGTH).unwrap_err();
    assert!(why.starts_with("the closest fit lines up"), "{why}");
    // However they're moved.
    for seed in 40..45 {
        let other = subtitles_of(&dialogue(seed), |_| 2.0, seed + 100);
        assert!(fit(&lines, &Reference::Subtitles(other), LENGTH).is_err());
    }
}

#[test]
fn a_poor_fit_is_refused() {
    let lines = dialogue(51);
    // Only half the lines are the video's; the rest are another translation's, timed apart.
    let mut cues: Vec<(f64, f64)> = subtitles_of(&lines, |_| 5.0, 52)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
        .map(|(_, c)| c)
        .collect();
    cues.extend(
        subtitles_of(&dialogue(53), |_| 0.0, 54)
            .into_iter()
            .step_by(2),
    );
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    let why = fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap_err();
    assert!(why.contains("at least 65% is needed"), "{why}");
}

#[test]
fn subtitles_longer_than_the_video_are_refused() {
    let lines = dialogue(61);
    let cues = subtitles_of(&lines, |_| 0.0, 62);
    let why = fit(
        &lines,
        &Reference::Subtitles(cues.clone()),
        Some(10.0 * 60.0),
    )
    .unwrap_err();
    assert!(why.contains("longer than the video"), "{why}");
    // Within what a move could explain, but a minute of lines would end past the video.
    let last = lines.last().unwrap().1;
    let why = fit(&lines, &Reference::Subtitles(cues), Some(last - 60.0)).unwrap_err();
    assert!(why.contains("outside the video"), "{why}");
}

#[test]
fn too_few_lines_are_refused() {
    let lines = &dialogue(71)[..MIN_MATCHED - 1];
    let cues = subtitles_of(lines, |_| 0.0, 72);
    assert!(fit(lines, &Reference::Subtitles(cues), LENGTH).is_err());
}

#[test]
fn speech_fits_a_moved_copy_and_not_another_episode() {
    let lines = dialogue(81);
    let speech = speech_of(&lines, 2.0, 82);
    let fitted = super::fit(&lines, &Reference::Speech(speech), LENGTH).unwrap();
    assert!((fitted.offset_at(100.0) - 2.0).abs() < 1.0, "{fitted:?}");
    assert!(fitted.matched * 100 >= fitted.lines * 90, "{fitted:?}");
    for seed in 83..86 {
        let other = speech_of(&dialogue(seed), 0.0, seed + 100);
        let why = super::fit(&lines, &Reference::Speech(other), LENGTH).unwrap_err();
        assert!(why.contains("speech"), "{why}");
    }
}

#[test]
fn speech_everywhere_says_nothing() {
    let lines = dialogue(91);
    let speech = vec![(0.0, 24.0 * 60.0)];
    let why = fit(&lines, &Reference::Speech(speech), LENGTH).unwrap_err();
    assert!(why.contains("almost any timing"), "{why}");
}

/// `n` cues at random times over 24 minutes: a dense track, none of them this script's.
fn scattered(n: usize, seed: u64) -> Vec<(f64, f64)> {
    let mut dice = Dice(seed);
    let mut cues: Vec<(f64, f64)> = (0..n)
        .map(|_| {
            let start = dice.between(0.0, 24.0 * 60.0);
            (start, start + 1.5)
        })
        .collect();
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    cues
}

#[test]
fn a_line_repeated_counts_once() {
    // 15 timings that do fit, each twice, and 10 each three times: too few to tell.
    for (distinct, times) in [(15, 2), (10, 3)] {
        let all = dialogue(111);
        let base: Vec<(f64, f64)> = all
            .iter()
            .step_by(all.len() / distinct)
            .take(distinct)
            .copied()
            .collect();
        let cues = subtitles_of(&base, |_| 0.0, 112);
        let lines: Vec<(f64, f64)> = (0..times).flat_map(|_| base.iter().copied()).collect();
        let why = fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap_err();
        assert!(
            why.contains("at times of their own"),
            "{distinct} x {times}: {why}"
        );
    }
}

#[test]
fn a_dense_track_doesnt_fit_another_episodes_short_script_by_chance() {
    // 30 lines of another episode against 900 cues: at some timing many line up by chance.
    for seed in 0..20 {
        let all = dialogue(200 + seed);
        let lines: Vec<(f64, f64)> = all.iter().step_by(all.len() / 30).copied().collect();
        let fitted = fit(
            &lines,
            &Reference::Subtitles(scattered(900, 300 + seed)),
            LENGTH,
        );
        assert!(fitted.is_err(), "{seed}: {fitted:?}");
    }
}

#[test]
fn the_episodes_own_lines_still_fit_a_dense_track() {
    let lines = dialogue(401);
    let mut cues = subtitles_of(&lines, |_| 3.0, 402);
    cues.extend(scattered(600, 403));
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    let fitted = super::fit(&lines, &Reference::Subtitles(cues), LENGTH).unwrap();
    assert!((fitted.offset_at(100.0) - 3.0).abs() < 0.1, "{fitted:?}");
}
