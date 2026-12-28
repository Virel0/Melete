//! Hearing a video: its audio decoded with ffmpeg a block at a time, its speech found and read
//! into lines.

use std::process::Stdio;

use tokio::io::{AsyncRead, AsyncReadExt};

use super::*;

/// What reading a video gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Lines, in the language given (its code).
    Lines(Vec<Cue>, &'static str),
    /// No one speaks.
    Nothing,
    /// It couldn't be read: ffmpeg's or the model's word.
    Failed(String),
    /// The local AI or subtitles were turned off meanwhile.
    Stopped,
}

/// Reads the audio of `video` with `ffmpeg` and `listener`, waiting while `busy` says a video
/// is transcoded and stopping once `still` says subtitles are no longer wanted.
pub async fn hear<L, B, S, F>(
    listener: Arc<L>,
    ffmpeg: &Path,
    video: &Due,
    busy: &B,
    still: S,
) -> Heard
where
    L: Listener,
    B: Fn() -> bool,
    S: Fn() -> F,
    F: Future<Output = bool>,
{
    let Some(track) = super::super::audio_track(&video.info.audio) else {
        return Heard::Failed("the file has no audio track".to_owned());
    };
    let codes = listener.languages();
    let tagged = super::super::tagged_language(track.language.as_deref(), &codes);
    let mut child = match decoder(ffmpeg, &video.path, &format!("0:{}", track.index)) {
        Ok(child) => child,
        Err(err) => return Heard::Failed(format!("ffmpeg didn't start: {err}")),
    };
    let (Some(mut audio), Some(errors)) = (child.stdout.take(), child.stderr.take()) else {
        return Heard::Failed("ffmpeg's output couldn't be read".to_owned());
    };
    let said = tokio::spawn(read_all(errors));
    let mut heard = Hearing::new(tagged);
    let mut bytes = vec![0_u8; BLOCK * 2];
    loop {
        let filled = match fill(&mut audio, &mut bytes).await {
            Ok(filled) => filled,
            Err(err) => return Heard::Failed(format!("ffmpeg's audio couldn't be read: {err}")),
        };
        let ended = filled < bytes.len();
        heard.take(bytes.get(..filled).unwrap_or_default());
        while busy() {
            tokio::time::sleep(WAIT).await;
            if !still().await {
                return Heard::Stopped;
            }
        }
        if !still().await {
            return Heard::Stopped;
        }
        if let Err(err) = heard.listen(&listener, ended).await {
            return Heard::Failed(err);
        }
        if ended {
            break;
        }
    }
    match child.wait().await {
        Ok(status) if status.success() => heard.finish(&codes),
        Ok(_) => Heard::Failed(said.await.unwrap_or_default()),
        Err(err) => Heard::Failed(format!("ffmpeg failed: {err}")),
    }
}

/// The samples of raw 16-bit audio.
pub fn samples(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
}

/// What's been heard so far of one video: the audio not yet read, the lines found, and the
/// language once it's known.
struct Hearing {
    waiting: Vec<f32>,
    /// Seconds into the recording `waiting` starts at.
    from: f64,
    cues: Vec<Cue>,
    tagged: Option<usize>,
    language: Option<usize>,
}

impl Hearing {
    fn new(tagged: Option<usize>) -> Self {
        Self {
            waiting: Vec::new(),
            from: 0.0,
            cues: Vec::new(),
            tagged,
            language: None,
        }
    }

    /// Adds raw 16-bit audio to what's waiting.
    fn take(&mut self, bytes: &[u8]) {
        self.waiting.extend(samples(bytes));
    }

    /// Reads what's waiting, keeping back speech that runs on past it unless the audio has
    /// `ended`.
    async fn listen<L: Listener>(&mut self, listener: &Arc<L>, ended: bool) -> Result<(), String> {
        let samples = std::mem::take(&mut self.waiting);
        let listener = listener.clone();
        let (tagged, language) = (self.tagged, self.language);
        let read = tokio::task::spawn_blocking(move || {
            let found = listen(&*listener, &samples, ended, language.or(tagged));
            (found, samples)
        });
        let (found, samples) = read.await.map_err(|err| err.to_string())?;
        let (cues, used, language) = found.map_err(|err| format!("{err:#}"))?;
        self.language = self.language.or(language);
        let from = self.from;
        self.cues.extend(cues.into_iter().map(|cue| Cue {
            start: cue.start + from,
            end: cue.end + from,
            text: cue.text,
        }));
        #[allow(clippy::cast_precision_loss, reason = "sample counts of a recording")]
        let used_seconds = used as f64 / RATE as f64;
        self.from += used_seconds;
        self.waiting = samples.get(used..).unwrap_or_default().to_vec();
        Ok(())
    }

    fn finish(self, codes: &[&'static str]) -> Heard {
        match (
            self.cues.is_empty(),
            self.language.and_then(|l| codes.get(l)),
        ) {
            (false, Some(code)) => Heard::Lines(self.cues, code),
            _ => Heard::Nothing,
        }
    }
}

/// The lines said in `samples`, read by `listener`, in `language` or else the one it hears;
/// how many samples were read, which is all of them unless speech runs on past them and the
/// audio hasn't `ended`; and the language they're in, when anyone speaks.
///
/// # Errors
///
/// When the model fails.
pub fn listen<L: Listener + ?Sized>(
    listener: &L,
    samples: &[f32],
    ended: bool,
    language: Option<usize>,
) -> anyhow::Result<(Vec<Cue>, usize, Option<usize>)> {
    let probabilities = listener.speech(samples)?;
    let mut spans = spans(&probabilities, samples.len());
    let mut used = samples.len();
    if !ended
        && let Some(last) = spans.last()
        && last.end == samples.len()
        && last.start > 0
    {
        used = last.start;
        spans.pop();
    }
    let joined = Joined::of(samples, &spans);
    if joined.samples.is_empty() {
        return Ok((Vec::new(), used, language));
    }
    let language = match language {
        Some(language) => language,
        None => {
            let heard = joined.samples.len().min(HEARD_FOR_LANGUAGE);
            listener.language(joined.samples.get(..heard).unwrap_or_default())?
        }
    };
    Ok((listener.cues(&joined, language)?, used, Some(language)))
}

/// ffmpeg decoding the audio track `track` (as its `-map` names it) of `file` to 16 kHz mono, as
/// 16-bit samples.
///
/// # Errors
///
/// When it can't be started.
pub fn decoder(ffmpeg: &Path, file: &Path, track: &str) -> std::io::Result<tokio::process::Child> {
    let mut input = std::ffi::OsString::from("file:");
    input.push(file);
    crate::transcode::background(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-map", track, "-vn", "-sn", "-dn", "-ac", "1"])
        .args(["-ar", &RATE.to_string(), "-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
}

/// Reads into `buffer` until it's full or the stream ends: how much was read.
///
/// # Errors
///
/// When the stream can't be read.
pub async fn fill<R: AsyncRead + Unpin>(
    stream: &mut R,
    buffer: &mut [u8],
) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let Some(rest) = buffer.get_mut(filled..) else {
            break;
        };
        match stream.read(rest).await? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// The start of what ffmpeg said on its error stream.
pub async fn read_all<R: AsyncRead + Unpin>(mut stream: R) -> String {
    let mut said = String::new();
    let _ = stream.read_to_string(&mut said).await;
    let said = said.trim();
    if said.is_empty() {
        "ffmpeg couldn't decode the audio".to_owned()
    } else {
        said.chars().take(200).collect()
    }
}
