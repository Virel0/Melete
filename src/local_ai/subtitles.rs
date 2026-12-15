//! Subtitles made on the server for videos that have none, in the language spoken: voice
//! activity finds where people speak, and only that speech, joined end to end with a moment of
//! quiet between, is read by the speech-to-text model, whose timed lines are placed back where
//! they were said. Kept as
//! WebVTT in the data folder (`subtitles/machine/`), never in the library, and styled as ASS
//! when a player asks ([`styled`]).
//!
//! Off by default (`MELETE_LOCAL_AI_SUBTITLES`): an admin picks the small model or the large
//! one. A video is read in the background ([`making`]), one at a time, a few minutes of its
//! audio at a time, on the local AI's cores and never while a video is transcoded.

use std::ops::Range;

use super::catalogue::{Model, SPEECH_TO_TEXT, SPEECH_TO_TEXT_TINY};
use crate::probe::AudioStream;

pub mod making;
#[cfg(feature = "local-ai")]
pub mod model;
pub mod styled;
#[cfg(feature = "local-ai")]
pub mod voice;

#[cfg(test)]
mod tests;

/// A machine-made subtitle's id in a file's subtitle list: `m` and 8 hex digits from what it
/// is (`speech:<language>` for one made from the speech), so it stays put while other tracks
/// come and go.
pub fn track_id(what: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("machine:{what}").as_bytes());
    let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("m{hex}")
}

/// Which model makes subtitles for videos that have none (`MELETE_LOCAL_AI_SUBTITLES`).
pub const SUBTITLES_SETTING: &str = "MELETE_LOCAL_AI_SUBTITLES";

/// The choices for [`SUBTITLES_SETTING`]: the first is the default.
pub const SUBTITLES_CHOICES: &[crate::settings::Choice] = &[
    crate::settings::Choice::new("off", "Off"),
    crate::settings::Choice::new(
        "small",
        "The small model: quick, and good in English only (about 400 MB of memory)",
    ),
    crate::settings::Choice::new(
        "large",
        "The large model: slow on a CPU, good in many languages (about 6 GB of memory)",
    ),
];

/// The speech-to-text model `chosen` names; none when subtitles are off.
pub fn chosen_model(chosen: Option<&str>) -> Option<Model> {
    match chosen.map(str::trim) {
        Some("small") => Some(SPEECH_TO_TEXT_TINY),
        Some("large") => Some(SPEECH_TO_TEXT),
        _ => None,
    }
}

/// Samples a second the models read.
pub const RATE: usize = 16_000;

/// Samples voice activity gives one probability for (32 ms).
pub const CHUNK: usize = 512;

/// Speech starts where its probability reaches this…
const START: f32 = 0.5;

/// …and stops where it falls under this, so a word that dips doesn't cut a line in two.
const STOP: f32 = 0.35;

/// Speech this close to the speech before it is taken as the same: a pause between words.
const PAUSE: usize = RATE;

/// Speech shorter than this is a cough or a click, not words.
const SHORTEST: usize = RATE / 4;

/// Room kept around speech, so its first and last sounds aren't clipped.
const ROOM: usize = RATE / 5;

/// The stretches of `samples` samples, in samples, where people speak, from voice activity's
/// `probabilities` (one for each [`CHUNK`]): each widened by a little room, with pauses inside
/// them, in order and apart.
pub fn spans(probabilities: &[f32], samples: usize) -> Vec<Range<usize>> {
    let mut heard: Vec<Range<usize>> = Vec::new();
    let mut open: Option<usize> = None;
    for (i, &p) in probabilities.iter().enumerate() {
        let at = (i * CHUNK).min(samples);
        match open {
            None if p >= START => open = Some(at),
            Some(from) if p < STOP => {
                heard.push(from..at);
                open = None;
            }
            _ => {}
        }
    }
    if let Some(from) = open {
        heard.push(from..samples);
    }
    let mut joined: Vec<Range<usize>> = Vec::new();
    for span in heard {
        match joined.last_mut() {
            Some(last) if span.start - last.end < PAUSE => last.end = span.end,
            _ => joined.push(span),
        }
    }
    // Spans are at least a pause apart, more than the room on both sides, so none overlap.
    joined
        .into_iter()
        .filter(|s| s.len() >= SHORTEST)
        .map(|s| s.start.saturating_sub(ROOM)..(s.end + ROOM).min(samples))
        .collect()
}

/// The quiet put between two pieces of speech when they're joined, so speech to text hears
/// where one stops and ends its line there rather than running it on into the next.
const QUIET: usize = RATE;

/// Speech joined end to end with a moment of quiet between, with where each piece was in the
/// recording.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Joined {
    /// The speech.
    pub samples: Vec<f32>,
    /// Each piece's first sample here and in the recording, and its length.
    pieces: Vec<(usize, usize, usize)>,
}

impl Joined {
    /// The `spans` of `samples`, joined.
    pub fn of(samples: &[f32], spans: &[Range<usize>]) -> Self {
        let mut joined = Self::default();
        for span in spans {
            let Some(piece) = samples.get(span.clone()) else {
                continue;
            };
            if !joined.pieces.is_empty() {
                joined.samples.resize(joined.samples.len() + QUIET, 0.0);
            }
            joined
                .pieces
                .push((joined.samples.len(), span.start, piece.len()));
            joined.samples.extend_from_slice(piece);
        }
        joined
    }

    /// Where something starting at sample `at` here starts in the recording: in the quiet
    /// between two pieces, where the next one starts.
    fn start_of(&self, at: usize) -> usize {
        match self.pieces.iter().find(|&&(here, _, len)| at < here + len) {
            Some(&(here, there, _)) => there + at.saturating_sub(here),
            None => self.end_of(at),
        }
    }

    /// Where something ending at sample `at` here (just after its last) ends in the recording:
    /// in the quiet after a piece, where that one ends.
    fn end_of(&self, at: usize) -> usize {
        match self.pieces.iter().rev().find(|&&(here, _, _)| here < at) {
            Some(&(here, there, len)) => there + (at - here).min(len),
            None => self.pieces.first().map_or(at, |&(_, there, _)| there),
        }
    }

    /// The seconds in the recording of a stretch from `start` to `end` seconds here: each end
    /// stays with the speech it belongs to, never in the quiet between pieces.
    pub fn placed(&self, start: f32, end: f32) -> (f64, f64) {
        let sample = |seconds: f32| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "seconds of a recording, never negative once clamped"
            )]
            let at = (f64::from(seconds.max(0.0)) * RATE as f64).round() as usize;
            at
        };
        let first = self.start_of(sample(start));
        let last = self.end_of(sample(end)).max(first);
        #[allow(clippy::cast_precision_loss, reason = "sample counts of a recording")]
        let seconds = |at: usize| at as f64 / RATE as f64;
        (seconds(first), seconds(last))
    }
}

/// One line of subtitles: when it shows and hides, in seconds from the start, and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// When it shows.
    pub start: f64,
    /// When it hides.
    pub end: f64,
    /// What it says.
    pub text: String,
}

/// The shortest time a line stays on screen.
const SHORTEST_CUE: f64 = 0.5;

impl Cue {
    /// A line saying `text` from `start` to `end`, its spaces tidied; none when it says
    /// nothing. One that would end before it starts stays up a moment.
    pub fn new(start: f64, end: f64, text: &str) -> Option<Self> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        Some(Self {
            start,
            end: end.max(start + SHORTEST_CUE),
            text,
        })
    }
}

/// `cues` as a WebVTT file, with a note saying which model made them.
pub fn webvtt(cues: &[Cue], model: &str) -> String {
    let mut out = format!("WEBVTT\n\nNOTE Made by speech to text ({model}) on this server\n\n");
    for cue in cues {
        let text = cue
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        out.push_str(&format!(
            "{} --> {}\n{text}\n\n",
            timestamp(cue.start),
            timestamp(cue.end)
        ));
    }
    out
}

/// `seconds` as WebVTT writes a time: `01:02:03.456`.
fn timestamp(seconds: f64) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a time within a video, never negative once clamped"
    )]
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        millis / 3_600_000,
        millis / 60_000 % 60,
        millis / 1000 % 60,
        millis % 1000
    )
}

/// The audio track subtitles are made from: the one the file marks as the default, else its
/// first.
pub fn audio_track(tracks: &[AudioStream]) -> Option<&AudioStream> {
    tracks.iter().find(|t| t.default).or_else(|| tracks.first())
}

/// The place in `codes` (a model's languages, as two-letter codes where there's one) of the
/// language a track is tagged with; none when it has no tag the model knows.
pub fn tagged_language(tag: Option<&str>, codes: &[&str]) -> Option<usize> {
    let language = crate::languages::Language::parse(tag?)?;
    codes.iter().position(|code| *code == language.base)
}
