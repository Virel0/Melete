//! Fitting a fetched script's timing to the library's video, and refusing when it doesn't fit.
//!
//! The script's spoken lines are matched against what the video is known to hold: its own plain
//! subtitles (each line's start against theirs, within [`TOLERANCE`]), or else the stretches
//! where the local AI hears speech (each line's middle inside one). The offsets that line up
//! the most lines are found from every pairing, and the script is moved by one of them, or by
//! up to three in turn when the video's intro or a cut differs from the release the
//! script was made for; a piece more costs [`penalty`] lines, so a fit isn't split to chase
//! chance. It's kept only when the fit is clearly good: at least [`SUBTITLES_FIT`] (against
//! subtitles) or [`SPEECH_FIT`] (against speech, which also has to beat the typical offset by
//! [`SPEECH_CONTRAST`]) of the lines, every piece as well, and at least [`MIN_MATCHED`] lines;
//! and when the lines, moved, stay inside the video.

/// How far a line's start may be from a plain subtitle's to count as the same line.
pub const TOLERANCE: f64 = 0.4;

/// The furthest a script is moved: a longer or missing intro, a recap, a sponsor card.
pub const MAX_OFFSET: f64 = 300.0;

/// The most a piece is moved apart from the piece before it.
pub const MAX_STEP: f64 = 180.0;

/// The fewest lines a piece has.
pub const MIN_PIECE: usize = 10;

/// The share of lines that must fit the video's own subtitles.
pub const SUBTITLES_FIT: f64 = 0.65;

/// The share of lines that must fall in speech…
pub const SPEECH_FIT: f64 = 0.8;

/// …and by how much more than at the typical offset, since speech fills much of an episode.
pub const SPEECH_CONTRAST: f64 = 0.25;

/// The fewest lines that must fit, each at a time of its own.
pub const MIN_MATCHED: usize = 20;

/// How far above chance a fit must be, in standard deviations: what would line up at a random
/// timing, from how much of the video the reference covers, is never enough.
pub const CHANCE_MARGIN: f64 = 5.0;

/// The share of lines that may fall outside the video once moved.
const OUTSIDE: f64 = 0.02;

/// Steps offsets are tried at, in seconds.
const STEP: f64 = 0.1;

/// How many of the best offsets are tried as pieces.
const PEAKS: usize = 6;

/// What a script's timing is checked against.
#[derive(Debug, Clone)]
pub enum Reference {
    /// The video's own plain subtitles: (start, end) of each line, in seconds.
    Subtitles(Vec<(f64, f64)>),
    /// Where the local AI hears speech: (start, end) of each stretch, in order and apart.
    #[cfg_attr(
        not(any(feature = "local-ai", test)),
        allow(dead_code, reason = "heard only in a build with the local AI")
    )]
    Speech(Vec<(f64, f64)>),
}

impl Reference {
    /// What it is, as kept.
    pub fn kind(&self) -> &'static str {
        match self {
            Reference::Subtitles(_) => "subtitles",
            Reference::Speech(_) => "speech",
        }
    }
}

pub use super::keeping::Piece;

/// A fit that's good enough to keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    /// In order; the first from 0.
    pub pieces: Vec<Piece>,
    /// Spoken lines that fit, of `lines`.
    pub matched: usize,
    pub lines: usize,
}

impl Fit {
    /// How far a line starting at `t` (in the script's time) moves.
    pub fn offset_at(&self, t: f64) -> f64 {
        self.pieces
            .iter()
            .rev()
            .find(|p| p.from <= t)
            .or(self.pieces.first())
            .map_or(0.0, |p| p.offset)
    }
}

/// Fits `lines` (a script's spoken lines, (start, end) in seconds) to the video
/// `reference` describes, `duration` seconds long when known. Why not, when it doesn't fit.
pub fn fit(
    lines: &[(f64, f64)],
    reference: &Reference,
    duration: Option<f64>,
) -> Result<Fit, String> {
    let lines = distinct(lines);
    let n = lines.len();
    if n < MIN_MATCHED {
        return Err(format!(
            "the subtitles have only {n} lines of dialogue at times of their own to fit"
        ));
    }
    check_length(&lines, duration)?;
    let (offsets, typical) = match reference {
        Reference::Subtitles(cues) => (subtitle_offsets(&lines, &starts(cues)), 0.0),
        Reference::Speech(spans) => speech_offsets(&lines, spans),
    };
    if offsets.is_empty() {
        return Err("nothing in the subtitles lines up with the video".to_owned());
    }
    let hits: Vec<Vec<bool>> = offsets
        .iter()
        .map(|&o| lines.iter().map(|l| hit(reference, *l, o)).collect())
        .collect();
    let (cuts, chosen, matched) = best_pieces(&hits, &offsets);
    let pieces = pieces_of(&lines, &offsets, &cuts, &chosen);
    let fit = Fit {
        pieces,
        matched,
        lines: n,
    };
    let chance = Chance {
        typical,
        covered: covered(reference, duration),
    };
    judge(&fit, reference, &hits, &cuts, &chosen, chance)?;
    check_inside(&lines, &fit, duration)?;
    Ok(fit)
}

/// `lines` in order of their starts, each starting more than [`TOLERANCE`] after the one before:
/// a line repeated (or two at once) counts once, so repeats can't make up a fit.
fn distinct(lines: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut sorted = lines.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut kept: Vec<(f64, f64)> = Vec::with_capacity(sorted.len());
    for line in sorted {
        if kept.last().is_none_or(|last| line.0 - last.0 > TOLERANCE) {
            kept.push(line);
        }
    }
    kept
}

/// The share of the video where a line would count as fitting `reference` at a random timing:
/// within [`TOLERANCE`] of a subtitle's start, or inside speech.
fn covered(reference: &Reference, duration: Option<f64>) -> f64 {
    let mut spans: Vec<(f64, f64)> = match reference {
        Reference::Subtitles(cues) => cues
            .iter()
            .map(|c| (c.0 - TOLERANCE, c.0 + TOLERANCE))
            .collect(),
        Reference::Speech(spans) => spans.clone(),
    };
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (
        spans.first().map(|s| s.0),
        spans.iter().map(|s| s.1).reduce(f64::max),
    ) else {
        return 0.0;
    };
    let mut total = 0.0;
    let mut reach = f64::NEG_INFINITY;
    for (start, end) in spans {
        let from = start.max(reach);
        if end > from {
            total += end - from;
        }
        reach = reach.max(end);
    }
    let length = (last - first).max(duration.unwrap_or(0.0));
    if length > 0.0 {
        (total / length).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// What a fit has to beat: the share of lines in speech at the typical offset (speech only), and
/// the share of the video where a line fits by chance.
#[derive(Debug, Clone, Copy)]
struct Chance {
    typical: f64,
    covered: f64,
}

/// The starts of `spans`, in order.
fn starts(spans: &[(f64, f64)]) -> Vec<f64> {
    let mut starts: Vec<f64> = spans.iter().map(|s| s.0).collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// Refuses a script longer than any move could fit into the video.
fn check_length(lines: &[(f64, f64)], duration: Option<f64>) -> Result<(), String> {
    let Some(duration) = duration else {
        return Ok(());
    };
    let first = lines.first().map_or(0.0, |l| l.0);
    let last = lines.iter().map(|l| l.1).fold(0.0, f64::max);
    if last - first > duration + MAX_STEP || last > duration + MAX_OFFSET {
        return Err(format!(
            "the subtitles run to {}, longer than the video ({}) by more than a different intro \
             or cut explains",
            minutes(last),
            minutes(duration)
        ));
    }
    Ok(())
}

/// Seconds as minutes and seconds, for messages.
fn minutes(seconds: f64) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a time in an episode"
    )]
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The place of offset `o` among the steps tried.
fn bin(o: f64) -> Option<usize> {
    let at = ((o + MAX_OFFSET) / STEP).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to be between 0 and the number of steps"
    )]
    (0.0..=2.0 * MAX_OFFSET / STEP)
        .contains(&at)
        .then_some(at as usize)
}

/// The offset at step `b`.
fn offset_of(b: usize) -> f64 {
    #[allow(clippy::cast_precision_loss, reason = "a few thousand steps")]
    let b = b as f64;
    b * STEP - MAX_OFFSET
}

fn steps() -> usize {
    bin(MAX_OFFSET).unwrap_or(0) + 1
}

/// The offsets that pair the most line starts with a subtitle's, best first, each worked out
/// as the middle of the pairings near it.
fn subtitle_offsets(lines: &[(f64, f64)], starts: &[f64]) -> Vec<f64> {
    let mut counts = vec![0_usize; steps()];
    let mut differences = Vec::new();
    for &(start, _) in lines {
        let from = starts.partition_point(|&s| s < start - MAX_OFFSET);
        for &s in starts.get(from..).unwrap_or_default() {
            if s > start + MAX_OFFSET {
                break;
            }
            if let Some(b) = bin(s - start) {
                counts[b] += 1;
                differences.push(s - start);
            }
        }
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few steps"
    )]
    let reach = (TOLERANCE / STEP).round() as usize;
    let windowed = window(&counts, reach);
    differences.sort_by(f64::total_cmp);
    peaks(&windowed, 3)
        .into_iter()
        .map(|b| {
            let o = offset_of(b);
            let near: Vec<f64> = differences
                .iter()
                .copied()
                .filter(|d| (d - o).abs() <= TOLERANCE)
                .collect();
            near.get(near.len() / 2).copied().unwrap_or(o)
        })
        .collect()
}

/// The offsets that put the most line middles in speech, best first, each the middle of its
/// best stretch; and the share of lines in speech at the typical offset.
fn speech_offsets(lines: &[(f64, f64)], spans: &[(f64, f64)]) -> (Vec<f64>, f64) {
    let size = steps();
    let mut change = vec![0_i64; size + 1];
    for &(start, end) in lines {
        let middle = f64::midpoint(start, end);
        for &(s, e) in spans {
            let (low, high) = (s - middle, e - middle);
            if high < -MAX_OFFSET || low > MAX_OFFSET {
                continue;
            }
            let from = bin(low.max(-MAX_OFFSET)).unwrap_or(0);
            let to = bin(high.min(MAX_OFFSET)).unwrap_or(size - 1);
            change[from] += 1;
            change[to + 1] -= 1;
        }
    }
    let mut counts = Vec::with_capacity(size);
    let mut running = 0_i64;
    for c in change.iter().take(size) {
        running += c;
        counts.push(usize::try_from(running).unwrap_or(0));
    }
    let mut sorted = counts.clone();
    sorted.sort_unstable();
    #[allow(clippy::cast_precision_loss, reason = "line counts")]
    let typical = sorted.get(size / 2).copied().unwrap_or(0) as f64 / lines.len().max(1) as f64;
    let offsets = peaks(&counts, 1)
        .into_iter()
        .map(|b| {
            // The middle of the run of steps as good as this one.
            let best = counts[b];
            let (mut low, mut high) = (b, b);
            while low > 0 && counts[low - 1] == best {
                low -= 1;
            }
            while high + 1 < size && counts[high + 1] == best {
                high += 1;
            }
            offset_of(usize::midpoint(low, high))
        })
        .collect();
    (offsets, typical)
}

/// Each step's count summed with its neighbours `reach` steps either side.
fn window(counts: &[usize], reach: usize) -> Vec<usize> {
    let mut sums = vec![0; counts.len()];
    let mut running = 0;
    for i in 0..counts.len() + reach {
        if let Some(c) = counts.get(i) {
            running += c;
        }
        if i > 2 * reach
            && let Some(c) = counts.get(i - 2 * reach - 1)
        {
            running -= c;
        }
        if i >= reach
            && let Some(sum) = sums.get_mut(i - reach)
        {
            *sum = running;
        }
    }
    sums
}

/// The steps with the highest counts (at least `least`), best first, at most [`PEAKS`], each
/// at least two seconds from a better one.
fn peaks(counts: &[usize], least: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..counts.len()).filter(|&b| counts[b] >= least).collect();
    order.sort_by(|a, b| counts[*b].cmp(&counts[*a]).then(a.cmp(b)));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few steps"
    )]
    let apart = (2.0 / STEP) as usize;
    let mut chosen: Vec<usize> = Vec::new();
    for b in order {
        if chosen.iter().all(|c| c.abs_diff(b) > apart) {
            chosen.push(b);
            if chosen.len() == PEAKS {
                break;
            }
        }
    }
    chosen
}

/// Whether `line`, moved by `offset`, fits `reference`.
fn hit(reference: &Reference, line: (f64, f64), offset: f64) -> bool {
    match reference {
        Reference::Subtitles(cues) => {
            let at = line.0 + offset;
            cues.iter().any(|c| (c.0 - at).abs() <= TOLERANCE)
        }
        Reference::Speech(spans) => {
            let at = f64::midpoint(line.0, line.1) + offset;
            let i = spans.partition_point(|s| s.1 < at);
            spans.get(i).is_some_and(|s| s.0 <= at)
        }
    }
}

/// What a piece more costs, in lines.
pub fn penalty(lines: usize) -> usize {
    (lines / 50).max(3)
}

/// The best way to cut the lines into up to three pieces, each moved by one of the
/// offsets: where they're cut (the first line of each piece after the first), which offset
/// each takes, and how many lines fit then.
fn best_pieces(hits: &[Vec<bool>], offsets: &[f64]) -> (Vec<usize>, Vec<usize>, usize) {
    let n = hits.first().map_or(0, Vec::len);
    let sums: Vec<Vec<usize>> = hits
        .iter()
        .map(|row| {
            let mut sum = vec![0];
            for &h in row {
                sum.push(sum.last().copied().unwrap_or(0) + usize::from(h));
            }
            sum
        })
        .collect();
    let within = |k: usize, from: usize, to: usize| sums[k][to] - sums[k][from];
    let near = |a: usize, b: usize| (offsets[a] - offsets[b]).abs() <= MAX_STEP;
    let best_in = |from: usize, to: usize| {
        (0..hits.len())
            .map(|k| (within(k, from, to), k))
            .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
            .unwrap_or((0, 0))
    };
    let (one, k) = best_in(0, n);
    let mut best = (one, Vec::new(), vec![k], one);
    let cost = penalty(n);
    for cut in MIN_PIECE..=n.saturating_sub(MIN_PIECE) {
        let ((a, ka), (b, kb)) = (best_in(0, cut), best_in(cut, n));
        if ka != kb && near(ka, kb) && a + b > best.0 + cost {
            best = (a + b - cost, vec![cut], vec![ka, kb], a + b);
        }
        for second in cut + MIN_PIECE..=n.saturating_sub(MIN_PIECE) {
            let (b, kb) = best_in(cut, second);
            let (c, kc) = best_in(second, n);
            let total = a + b + c;
            if ka != kb && kb != kc && near(ka, kb) && near(kb, kc) && total > best.0 + 2 * cost {
                best = (total - 2 * cost, vec![cut, second], vec![ka, kb, kc], total);
            }
        }
    }
    (best.1, best.2, best.3)
}

/// The pieces as kept: each from halfway between the last line before its cut and its first.
fn pieces_of(
    lines: &[(f64, f64)],
    offsets: &[f64],
    cuts: &[usize],
    chosen: &[usize],
) -> Vec<Piece> {
    chosen
        .iter()
        .enumerate()
        .map(|(i, &k)| Piece {
            from: match i.checked_sub(1).and_then(|c| cuts.get(c)) {
                Some(&cut) => f64::midpoint(lines[cut - 1].0, lines[cut].0),
                None => 0.0,
            },
            offset: (offsets[k] * 1000.0).round() / 1000.0,
        })
        .collect()
}

/// Refuses a fit that isn't clearly good, saying how close it came.
fn judge(
    fit: &Fit,
    reference: &Reference,
    hits: &[Vec<bool>],
    cuts: &[usize],
    chosen: &[usize],
    chance: Chance,
) -> Result<(), String> {
    let need = match reference {
        Reference::Subtitles(_) => SUBTITLES_FIT,
        Reference::Speech(_) => SPEECH_FIT,
    };
    #[allow(clippy::cast_precision_loss, reason = "line counts")]
    let share = |hit: usize, of: usize| hit as f64 / of.max(1) as f64;
    let whole = share(fit.matched, fit.lines);
    let percent = |s: f64| format!("{:.0}%", s * 100.0);
    let against = match reference {
        Reference::Subtitles(_) => "the video's own subtitles",
        Reference::Speech(_) => "the speech in the video",
    };
    if whole < need || fit.matched < MIN_MATCHED {
        return Err(format!(
            "the closest fit lines up {} of {} lines ({}) with {against}; at least {} is needed",
            fit.matched,
            fit.lines,
            percent(whole),
            percent(need)
        ));
    }
    let by_chance = |of: usize| {
        #[allow(clippy::cast_precision_loss, reason = "line counts")]
        let expected = of as f64 * chance.covered;
        (
            expected,
            expected + CHANCE_MARGIN * (expected * (1.0 - chance.covered)).sqrt(),
        )
    };
    let beats_chance = |hit: usize, of: usize| {
        #[allow(clippy::cast_precision_loss, reason = "line counts")]
        let hit = hit as f64;
        hit >= by_chance(of).1
    };
    if !beats_chance(fit.matched, fit.lines) {
        return Err(format!(
            "the closest fit lines up {} of {} lines with {against}, but about {:.0} would at \
             any timing, so it can't tell whether they belong to this episode",
            fit.matched,
            fit.lines,
            by_chance(fit.lines).0
        ));
    }
    let mut bounds = vec![0];
    bounds.extend_from_slice(cuts);
    bounds.push(fit.lines);
    for (i, &k) in chosen.iter().enumerate() {
        let (from, to) = (bounds[i], bounds[i + 1]);
        let fits = hits[k][from..to].iter().filter(|h| **h).count();
        if share(fits, to - from) < need {
            return Err(format!(
                "part of the subtitles ({} lines) fits {against} only {}",
                to - from,
                percent(share(fits, to - from))
            ));
        }
        if !beats_chance(fits, to - from) {
            return Err(format!(
                "part of the subtitles ({} lines) fits {against} {}, about as well as it would \
                 at any timing",
                to - from,
                percent(share(fits, to - from))
            ));
        }
    }
    if matches!(reference, Reference::Speech(_)) {
        let single = hits
            .iter()
            .map(|row| row.iter().filter(|h| **h).count())
            .max()
            .unwrap_or(0);
        if share(single, fit.lines) - chance.typical < SPEECH_CONTRAST {
            return Err(format!(
                "the speech fits the subtitles at almost any timing ({} at the best, {} \
                 typically), so it can't tell whether they belong to this episode",
                percent(share(single, fit.lines)),
                percent(chance.typical)
            ));
        }
    }
    Ok(())
}

/// Refuses a fit that moves more than a few lines outside the video, or too far.
fn check_inside(lines: &[(f64, f64)], fit: &Fit, duration: Option<f64>) -> Result<(), String> {
    if fit.pieces.iter().any(|p| p.offset.abs() > MAX_OFFSET) {
        return Err(
            "the subtitles would have to move further than a different intro explains".to_owned(),
        );
    }
    let end = duration.unwrap_or(f64::INFINITY) + 2.0;
    let outside = lines
        .iter()
        .filter(|l| {
            let o = fit.offset_at(l.0);
            l.0 + o < -2.0 || l.1 + o > end
        })
        .count();
    #[allow(clippy::cast_precision_loss, reason = "line counts")]
    if outside as f64 > OUTSIDE * lines.len() as f64 {
        return Err(format!(
            "{outside} lines would fall outside the video once fitted: it's another cut"
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
