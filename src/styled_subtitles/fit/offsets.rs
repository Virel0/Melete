//! Finding the offsets worth trying: every pairing of a line with the reference counted in
//! steps of [`STEP`] seconds over [`MAX_OFFSET`] either way, and the best of them taken.

use super::{MAX_OFFSET, PEAKS, STEP, TOLERANCE};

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
pub(super) fn subtitles(lines: &[(f64, f64)], starts: &[f64]) -> Vec<f64> {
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
pub(super) fn speech(lines: &[(f64, f64)], spans: &[(f64, f64)]) -> (Vec<f64>, f64) {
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
