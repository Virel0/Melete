//! What a fetched script's timing is checked against, in this order: the episode's own plain
//! subtitles (a text track in the file, else a text file beside it), else the speech the local
//! AI hears in it, in a build with the local AI and with it on. Without either, nothing can say
//! the timing fits, so nothing is fetched.

use super::fit::{MIN_MATCHED, Reference};
use super::{Episode, Tools};
use crate::subtitles::{self, Source};

/// The largest subtitle file beside a video that's read for its timings.
const MAX_BESIDE: u64 = 8 * 1024 * 1024;

/// What `episode`'s timing is known from; why nothing, when it can't be.
pub async fn of(tools: &Tools, episode: &Episode) -> Result<Reference, String> {
    if let Some(cues) = embedded(tools, episode).await {
        return Ok(Reference::Subtitles(cues));
    }
    if let Some(cues) = beside(episode).await {
        return Ok(Reference::Subtitles(cues));
    }
    speech(tools, episode).await
}

/// The cues of the file's first plain text track (not forced, not ASS) with enough of them.
async fn embedded(tools: &Tools, episode: &Episode) -> Option<Vec<(f64, f64)>> {
    let tracks = episode
        .probe
        .subtitles
        .iter()
        .filter(|s| s.text && !subtitles::is_ass(&s.codec) && !s.counts_as_forced());
    for track in tracks {
        let key = subtitles::embedded_key(
            episode.file_id,
            track.index,
            episode.size,
            episode.modified_at,
        );
        let source = Source::Embedded {
            video: &episode.video,
            index: track.index,
        };
        match subtitles::webvtt(&tools.ffmpeg, &tools.subtitles, &key, source).await {
            Ok(vtt) => {
                let cues = cue_times(&String::from_utf8_lossy(&vtt));
                if cues.len() >= MIN_MATCHED {
                    return Some(cues);
                }
            }
            Err(err) => tracing::warn!(
                file = episode.file_id,
                error = format!("{err:#}"),
                "an episode's subtitles couldn't be read to time styled ones by"
            ),
        }
    }
    None
}

/// The cues of the first plain subtitle file beside the video (SubRip or WebVTT, not forced)
/// with enough of them. Only the timing lines are read, so their text's encoding doesn't
/// matter.
async fn beside(episode: &Episode) -> Option<Vec<(f64, f64)>> {
    let video = episode.video.clone();
    tokio::task::spawn_blocking(move || {
        let found = subtitles::sidecars(&video).ok()?;
        found
            .iter()
            .filter(|s| !s.forced && matches!(s.codec.as_str(), "subrip" | "vtt"))
            .filter(|s| std::fs::metadata(&s.path).is_ok_and(|m| m.len() <= MAX_BESIDE))
            .filter_map(|s| std::fs::read(&s.path).ok())
            .map(|bytes| cue_times(&String::from_utf8_lossy(&bytes)))
            .find(|cues| cues.len() >= MIN_MATCHED)
    })
    .await
    .ok()
    .flatten()
}

/// Each cue's start and end in a SubRip or WebVTT file, from its `start --> end` lines, in
/// order. Lines that don't read are passed over.
pub fn cue_times(text: &str) -> Vec<(f64, f64)> {
    let mut cues: Vec<(f64, f64)> = text
        .lines()
        .filter_map(|line| {
            let (start, rest) = line.split_once("-->")?;
            let end = rest.split_whitespace().next()?;
            let (start, end) = (cue_time(start)?, cue_time(end)?);
            (end >= start).then_some((start, end))
        })
        .collect();
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    cues
}

/// A SubRip or WebVTT time (`HH:MM:SS,mmm`, `HH:MM:SS.mmm` or `MM:SS.mmm`), in seconds.
fn cue_time(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let parts: Vec<&str> = text.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] => ("0", *m, *s),
        _ => return None,
    };
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if !(digits(h) && digits(m) && digits(s)) {
        return None;
    }
    let (h, m, s): (f64, f64, f64) = (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?);
    (m < 60.0 && s < 60.0).then_some(h * 3600.0 + m * 60.0 + s)
}

/// The speech the local AI hears in the episode, when it's built in and on.
#[cfg(feature = "local-ai")]
async fn speech(tools: &Tools, episode: &Episode) -> Result<Reference, String> {
    let on = crate::local_ai::on(&tools.pool).await.unwrap_or(false);
    if !on {
        return Err(no_reference("the local AI is off"));
    }
    let Some(audio) = crate::local_ai::subtitles::audio_track(&episode.probe.audio) else {
        return Err(
            "the episode has no plain subtitles and no audio to time styled ones by".to_owned(),
        );
    };
    let spans = crate::local_ai::subtitles::voice::speech(
        &tools.models,
        &tools.ffmpeg,
        &episode.video,
        audio.index,
    )
    .await
    .map_err(|err| format!("the speech in the episode couldn't be heard: {err:#}"))?;
    if spans.len() < MIN_MATCHED / 2 {
        return Err(
            "too little speech is heard in the episode to time styled subtitles by".to_owned(),
        );
    }
    Ok(Reference::Speech(spans))
}

/// Without the local AI built in, only subtitles can say the timing fits.
#[cfg(not(feature = "local-ai"))]
async fn speech(_tools: &Tools, _episode: &Episode) -> Result<Reference, String> {
    Err(no_reference("this build has no local AI"))
}

/// Why nothing can be fetched without the episode's own subtitles.
fn no_reference(why: &str) -> String {
    format!(
        "the episode has no plain subtitles to check fetched ones' timing against, and {why} to \
         hear its speech instead"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_timing_of_subrip_and_webvtt() {
        let srt = "1\n00:00:01,500 --> 00:00:03,000\nHi\n\n2\n01:02:03,250 --> 01:02:04,000\nYes\n\n3\nbroken --> 00:00:01,000\n";
        assert_eq!(cue_times(srt), [(1.5, 3.0), (3723.25, 3724.0)]);
        let vtt = "WEBVTT\n\n00:05.000 --> 00:06.500 align:start\nHi\n\n00:00:07.000 --> 00:00:06.000\nBackwards\n";
        assert_eq!(cue_times(vtt), [(5.0, 6.5)]);
    }
}
