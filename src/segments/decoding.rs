//! Listening to files with ffmpeg: a stretch of one's audio, and an episode's opening and end
//! fingerprinted.

use super::*;

const DECODE_TIMEOUT: Duration = Duration::from_secs(300);

/// An episode's fingerprints: of its opening and, from `credits_from` seconds, of its end.
pub(super) struct Prints {
    pub(super) intro: Vec<u32>,
    pub(super) credits: Vec<u32>,
    pub(super) credits_from: f64,
    pub(super) duration: f64,
}

pub(super) enum Decoded {
    Prints(Prints),
    /// ffmpeg couldn't read its audio: kept as this version's answer.
    Failed(String),
    /// Ran out of time (a slow share, say), or its drive dropped out: tried again next run.
    Later,
}

/// An episode's opening and end, fingerprinted.
pub(super) async fn decode(ffmpeg: &Path, row: &Row) -> Decoded {
    match decode_ends(ffmpeg, row, &row.path()).await {
        Decoded::Failed(_) if !row.opens().await => Decoded::Later,
        decoded => decoded,
    }
}

/// The fingerprints of a file's opening and end.
async fn decode_ends(ffmpeg: &Path, row: &Row, path: &Path) -> Decoded {
    let opening = (row.duration * INTRO_SHARE).min(INTRO_MOST);
    let end = (row.duration * CREDITS_SHARE).min(CREDITS_MOST);
    let credits_from = (row.duration - end).max(opening);
    let intro = match audio(ffmpeg, path, 0.0, opening).await {
        Ok(Some(samples)) => fingerprint::fingerprint(&samples),
        Ok(None) => return Decoded::Later,
        Err(why) => return Decoded::Failed(why),
    };
    let credits = match audio(ffmpeg, path, credits_from, row.duration - credits_from).await {
        Ok(Some(samples)) => fingerprint::fingerprint(&samples),
        Ok(None) => return Decoded::Later,
        Err(why) => return Decoded::Failed(why),
    };
    Decoded::Prints(Prints {
        intro,
        credits,
        credits_from,
        duration: row.duration,
    })
}

/// `length` seconds of a file's first audio track from `start`, mono at the fingerprints'
/// rate; `None` when it took too long, `Err` with ffmpeg's word when it couldn't be read.
pub(super) async fn audio(
    ffmpeg: &Path,
    path: &Path,
    start: f64,
    length: f64,
) -> Result<Option<Vec<f32>>, String> {
    let child = crate::transcode::background(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        .args(["-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}")])
        .arg("-i")
        .arg(path)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1"])
        .args(["-ar", &fingerprint::RATE.to_string()])
        .args(["-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| format!("ffmpeg didn't start: {err}"))?;
    let Ok(out) = tokio::time::timeout(DECODE_TIMEOUT, child.wait_with_output()).await else {
        return Ok(None);
    };
    let out = out.map_err(|err| format!("ffmpeg failed: {err}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(200)
            .collect());
    }
    Ok(Some(
        out.stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
            .collect(),
    ))
}
