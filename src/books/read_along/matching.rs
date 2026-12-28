//! Matching a book's sentences to what was heard in its audiobook, for a time for each one.
//!
//! Both are long lists of words that say nearly the same: speech to text mishears a few in a
//! hundred, a narrator adds a credit, and a book has pages no one reads aloud. Runs of words
//! that come up once in each are where the two surely meet; between two of those the same is
//! done with shorter runs, and what's left is short enough to compare word by word. Sentences
//! misheard between two that were heard get the time between them, shared out by their length;
//! a stretch nobody read gets none.

use std::collections::HashMap;
use std::ops::Range;

use super::sentences::words;

/// The lengths of the runs of words looked for, longest first.
const RUNS: [usize; 4] = [8, 5, 3, 2];
/// Most pairs of words compared one by one between two meeting places.
const MOST_PAIRS: usize = 1 << 20;
/// How far apart two matched words may be, and how much further on one side than the other,
/// for each to vouch for the other: "the" matching some other "the" on its own means nothing.
const NEAR: usize = 4;
const SHIFT: usize = 2;
/// A sentence was heard when this share of its words was…
const HEARD: f64 = 0.5;
/// …and at least this many, or all of a shorter one's.
const FEWEST: usize = 3;
/// Text between two heard sentences was read aloud when the time between them is at least this
/// share of what it would take, and at most this many times it.
const TIME_FITS: Range<f64> = 0.4..3.0;
/// A sentence starts where the nearest pause ends, when that's within this many seconds.
const NEAR_PAUSE: f64 = 0.7;
/// The audiobook is of this text when this share of the shorter one's words match.
const SAME: f64 = 0.6;

/// A line heard: when, in seconds from the audiobook's start, and what was said.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// When a sentence is read, in seconds from the audiobook's start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Time {
    pub start: f64,
    pub end: f64,
}

/// A word heard and when.
struct Word {
    id: u32,
    start: f64,
    end: f64,
}

/// Words as numbers, the same for the same word.
#[derive(Default)]
struct Ids(HashMap<String, u32>);

impl Ids {
    fn of(&mut self, word: String) -> u32 {
        let next = u32::try_from(self.0.len()).unwrap_or(u32::MAX);
        *self.0.entry(word).or_insert(next)
    }
}

/// When each of `sentences` is read in an audiobook that says `lines`, with nobody speaking
/// during `pauses`, all in order; none for a sentence that isn't. No answer at all when the
/// audiobook isn't of this text (an abridgement that rewrites it, a translation, another book).
pub fn times(sentences: &[&str], lines: &[Line], pauses: &[Time]) -> Option<Vec<Option<Time>>> {
    let mut ids = Ids::default();
    let mut book: Vec<u32> = Vec::new();
    let mut spans: Vec<Range<usize>> = Vec::with_capacity(sentences.len());
    for sentence in sentences {
        let from = book.len();
        book.extend(words(sentence).into_iter().map(|w| ids.of(w)));
        spans.push(from..book.len());
    }
    let heard = timed(lines, &mut ids);
    let said: Vec<u32> = heard.iter().map(|w| w.id).collect();
    let mut pairs = Vec::new();
    meet(&book, &said, 0, 0, &mut pairs);
    let pairs = vouched(&pairs);
    let shorter = book.len().min(said.len());
    #[allow(clippy::cast_precision_loss, reason = "counts of a book's words")]
    if shorter == 0 || (pairs.len() as f64) < SAME * shorter as f64 {
        return None;
    }
    let mut times = heard_ones(&spans, &pairs, &heard);
    fill_in(&spans, &mut times, pauses);
    to_pauses(&mut times, pauses);
    Some(times)
}

/// Every word of `lines` with its time: a line's shared out by the length of its words.
fn timed(lines: &[Line], ids: &mut Ids) -> Vec<Word> {
    let mut out = Vec::new();
    for line in lines {
        let said = words(&line.text);
        #[allow(clippy::cast_precision_loss, reason = "lengths of words")]
        let length = |word: &String| word.chars().count() as f64 + 1.0;
        let whole: f64 = said.iter().map(length).sum();
        let mut at = line.start;
        for word in said {
            let start = at;
            at += (line.end - line.start).max(0.0) * length(&word) / whole;
            out.push(Word {
                id: ids.of(word),
                start,
                end: at,
            });
        }
    }
    out
}

/// Finds where `a` (at `ao` in the book) and `b` (at `bo` in what was heard) say the same,
/// adding the pairs of places in order.
fn meet(a: &[u32], b: &[u32], ao: usize, bo: usize, out: &mut Vec<(usize, usize)>) {
    // Each entry is a stretch of both still to do, or pairs found that come after it: a stack,
    // since a long book could nest deep.
    enum Todo {
        Stretch(Range<usize>, Range<usize>, usize),
        Run(usize, usize, usize),
    }
    let mut todo = vec![Todo::Stretch(0..a.len(), 0..b.len(), 0)];
    while let Some(next) = todo.pop() {
        let (x, y, from_run) = match next {
            Todo::Run(i, j, n) => {
                out.extend((0..n).map(|k| (ao + i + k, bo + j + k)));
                continue;
            }
            Todo::Stretch(x, y, run) => (x, y, run),
        };
        if x.is_empty() || y.is_empty() {
            continue;
        }
        if x.len().saturating_mul(y.len()) <= MOST_PAIRS {
            let (i, j) = (x.start, y.start);
            out.extend(
                common(&a[x], &b[y])
                    .into_iter()
                    .map(|(p, q)| (ao + i + p, bo + j + q)),
            );
            continue;
        }
        let found = RUNS.iter().enumerate().skip(from_run).find_map(|(at, &n)| {
            let runs = runs(&a[x.clone()], &b[y.clone()], n);
            (!runs.is_empty()).then_some((at, n, runs))
        });
        // Two long stretches with nothing in common: pages never read, or another text.
        let Some((at, n, runs)) = found else { continue };
        let mut pieces = Vec::with_capacity(runs.len() * 2 + 1);
        let (mut i, mut j) = (x.start, y.start);
        for (p, q) in runs {
            let (p, q) = (x.start + p, y.start + q);
            // Runs overlap: only what's new of each.
            let skip = i.saturating_sub(p).max(j.saturating_sub(q));
            if skip >= n {
                continue;
            }
            // Between runs of one length, shorter ones are next: at most four times over.
            pieces.push(Todo::Stretch(i..p + skip, j..q + skip, at + 1));
            pieces.push(Todo::Run(p + skip, q + skip, n - skip));
            (i, j) = (p + n, q + n);
        }
        pieces.push(Todo::Stretch(i..x.end, j..y.end, at + 1));
        todo.extend(pieces.into_iter().rev());
    }
}

/// Where runs of `n` words that come up once in `a` and once in `b` start in each, keeping the
/// most that are in the same order in both.
fn runs(a: &[u32], b: &[u32], n: usize) -> Vec<(usize, usize)> {
    let mut once: HashMap<&[u32], (Option<usize>, Option<usize>)> = HashMap::new();
    for (i, run) in a.windows(n).enumerate() {
        once.entry(run)
            .and_modify(|e| e.0 = None)
            .or_insert((Some(i), None));
    }
    let mut twice: std::collections::HashSet<&[u32]> = std::collections::HashSet::new();
    for (j, run) in b.windows(n).enumerate() {
        if let Some(e) = once.get_mut(run) {
            if e.1.is_some() {
                twice.insert(run);
            }
            e.1 = Some(j);
        }
    }
    let mut both: Vec<(usize, usize)> = once
        .iter()
        .filter(|(run, _)| !twice.contains(*run))
        .filter_map(|(_, &(i, j))| Some((i?, j?)))
        .collect();
    both.sort_unstable();
    longest_in_order(&both)
}

/// The longest of `pairs` (in order of the first of each) whose second places rise too.
fn longest_in_order(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // For each length, the pair that ends such a list lowest; and the pair before each.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (k, &(_, j)) in pairs.iter().enumerate() {
        let at = ends.partition_point(|&e| pairs[e].1 < j);
        before.push(at.checked_sub(1).map(|p| ends[p]));
        if at == ends.len() {
            ends.push(k);
        } else {
            ends[at] = k;
        }
    }
    let mut out = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(k) = at {
        out.push(pairs[k]);
        at = before[k];
    }
    out.reverse();
    out
}

/// The longest list of words `a` and `b` have in common, in order: the places in each. At most
/// [`MOST_PAIRS`] pairs of words.
fn common(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let width = b.len() + 1;
    let mut most = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            most[i * width + j] = if a[i] == b[j] {
                most[(i + 1) * width + j + 1] + 1
            } else {
                most[(i + 1) * width + j].max(most[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if most[(i + 1) * width + j] >= most[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The `pairs` that have another beside them saying the same of where the two texts meet.
fn vouched(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let near = |x: &(usize, usize), y: &(usize, usize)| {
        let (i, j) = (y.0 - x.0, y.1 - x.1);
        i.max(j) <= NEAR && i.abs_diff(j) <= SHIFT
    };
    pairs
        .iter()
        .enumerate()
        .filter(|(k, pair)| {
            let before = k.checked_sub(1).and_then(|k| pairs.get(k));
            before.is_some_and(|b| near(b, pair)) || pairs.get(k + 1).is_some_and(|n| near(pair, n))
        })
        .map(|(_, &pair)| pair)
        .collect()
}

/// The time of each sentence (its words at `spans` in the book) enough of whose words were
/// heard: from its first word heard to its last, with room for those misheard before and after.
fn heard_ones(
    spans: &[Range<usize>],
    pairs: &[(usize, usize)],
    heard: &[Word],
) -> Vec<Option<Time>> {
    let mut times: Vec<Option<Time>> = Vec::with_capacity(spans.len());
    let mut at = 0;
    let mut last_end = 0.0_f64;
    for span in spans {
        at += pairs[at..].iter().take_while(|p| p.0 < span.start).count();
        let own = &pairs[at..];
        let own = &own[..own.iter().take_while(|p| p.0 < span.end).count()];
        #[allow(clippy::cast_precision_loss, reason = "counts of a sentence's words")]
        let enough =
            own.len() >= FEWEST.min(span.len()) && own.len() as f64 >= HEARD * span.len() as f64;
        let time = own
            .first()
            .zip(own.last())
            .filter(|_| enough)
            .map(|(first, end)| {
                let (from, to) = (&heard[first.1], &heard[end.1]);
                #[allow(clippy::cast_precision_loss, reason = "counts of a sentence's words")]
                let room = |words: usize, word: &Word| words as f64 * (word.end - word.start);
                let start = (from.start - room(first.0 - span.start, from)).max(last_end);
                let end = (to.end + room(span.end - 1 - end.0, to)).max(start);
                Time { start, end }
            });
        if let Some(time) = time {
            // Room made for misheard words never runs into the next sentence heard.
            last_end = time.end;
        }
        times.push(time);
    }
    clip(&mut times);
    times
}

/// Ends each time no later than the next one starts.
fn clip(times: &mut [Option<Time>]) {
    let mut next = f64::INFINITY;
    for time in times.iter_mut().rev().flatten() {
        time.end = time.end.min(next);
        next = time.start;
    }
}

/// Gives the sentences between two heard ones the time between those, shared out by their
/// words, when somebody speaks in it for about as long as reading them takes: a heading
/// nobody read isn't in the quiet between two chapters.
fn fill_in(spans: &[Range<usize>], times: &mut [Option<Time>], pauses: &[Time]) {
    #[allow(clippy::cast_precision_loss, reason = "counts of a book's words")]
    let count = |k: usize| spans[k].len() as f64;
    let (words, seconds) = times
        .iter()
        .enumerate()
        .filter_map(|(k, t)| t.map(|t| (count(k), t.end - t.start)))
        .fold((0.0, 0.0), |(w, s), (words, time)| (w + words, s + time));
    if words == 0.0 || seconds == 0.0 {
        return;
    }
    let pace = seconds / words;
    let mut k = 0;
    while k < times.len() {
        let Some(before) = times[k] else {
            k += 1;
            continue;
        };
        let Some(to) = (k + 1..times.len()).find(|&n| times[n].is_some()) else {
            break;
        };
        let missing: f64 = (k + 1..to).map(count).sum();
        let until = times[to].map_or(0.0, |t| t.start);
        let room = until - before.end;
        let quiet: f64 = pauses[pauses.partition_point(|p| p.end <= before.end)..]
            .iter()
            .take_while(|p| p.start < until)
            .map(|p| p.end.min(until) - p.start.max(before.end))
            .sum();
        if missing > 0.0 && TIME_FITS.contains(&((room - quiet) / (missing * pace))) {
            let mut at = before.end;
            for (n, time) in times.iter_mut().enumerate().take(to).skip(k + 1) {
                let end = (at + room * count(n) / missing).min(until);
                // One without a word to say ("* * *") has no time.
                if count(n) > 0.0 {
                    *time = Some(Time { start: at, end });
                }
                at = end;
            }
        }
        k = to;
    }
}

/// Moves where each sentence starts to where the nearest pause ends, and the one before it to
/// end where that pause starts: speech to text places a line only roughly, and a narrator
/// nearly always stops between two sentences.
fn to_pauses(times: &mut [Option<Time>], pauses: &[Time]) {
    let mut before: Option<usize> = None;
    for k in 0..times.len() {
        let Some(time) = times[k] else { continue };
        let earliest = before.and_then(|b| times[b]).map_or(-1.0, |t| t.start);
        let after = pauses.partition_point(|p| p.end < time.start);
        let near = [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|at| pauses.get(at))
            .filter(|p| p.end > earliest && p.end < time.end)
            .map(|p| ((p.end - time.start).abs(), p))
            .filter(|(off, _)| *off <= NEAR_PAUSE)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, pause)) = near {
            times[k] = Some(Time {
                start: pause.end,
                end: time.end,
            });
            if let Some(last) = before.and_then(|b| times[b].as_mut())
                && last.end > pause.start - NEAR_PAUSE
            {
                last.end = pause.start.max(last.start);
            }
        }
        before = Some(k);
    }
}

#[cfg(test)]
mod tests;
