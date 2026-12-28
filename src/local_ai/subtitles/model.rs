//! The models that make subtitles, made from the checked files of the models folder and run
//! on the CPU on a few threads of their own: voice activity, and speech to text with the
//! tokenizer its text is read back with. And the background task that runs them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use burn::tensor::Device;
use helicon_models::whisper::text::WhisperText;
use helicon_models::{VoiceActivity, Whisper, WhisperConfig};
use sqlx::SqlitePool;

use super::super::catalogue::{Model, SPEECH_TO_TEXT_TINY, VOICE_ACTIVITY};
use super::super::files::read_checked;
use super::super::text::LoadError;
use super::making::{Listener, make_all};
use super::{Cue, Joined};
use crate::transcode::Transcoder;

/// How often the library is looked over for videos without subtitles, besides when asked.
const EVERY: Duration = Duration::from_secs(30 * 60);
/// How long after the server starts the first look waits.
const HOLD: Duration = Duration::from_secs(5 * 60);

/// Voice activity and speech to text, ready to read a recording.
pub struct SpeechModel {
    whisper: Whisper,
    text: WhisperText,
    voice: VoiceActivity,
    device: Device,
    threads: rayon::ThreadPool,
}

/// Every file of `model` in `folder`, each checked, in the catalogue's order.
fn read_all(folder: &Path, model: &Model) -> Result<Vec<Vec<u8>>, LoadError> {
    model
        .files
        .iter()
        .map(|file| read_checked(folder, file).map_err(|state| LoadError::File(file.name, state)))
        .collect()
}

impl SpeechModel {
    /// Speech to text as `speech` lists it and `config` shapes it (its weights, then its
    /// tokenizer), and voice activity as `voice` lists it, made from their files in `folder`,
    /// each checked first, running on at most `threads` cores.
    ///
    /// # Errors
    ///
    /// When a file isn't the catalogue's, or a model can't be made from them.
    pub fn load(
        folder: &Path,
        speech: &Model,
        config: &WhisperConfig,
        voice: &Model,
        threads: usize,
    ) -> Result<Self, LoadError> {
        let model = |e: helicon_models::Error| LoadError::Model(e.to_string());
        let device = Device::flex();
        let mut voice_files = read_all(folder, voice)?.into_iter();
        let voice =
            VoiceActivity::load(voice_files.next().unwrap_or_default(), &device).map_err(model)?;
        let mut speech_files = read_all(folder, speech)?.into_iter();
        let (Some(weights), Some(tokenizer)) = (speech_files.next(), speech_files.next()) else {
            return Err(LoadError::Model(
                "the catalogue lists no weights or tokenizer".to_owned(),
            ));
        };
        let text = WhisperText::from_bytes(&tokenizer).map_err(model)?;
        let whisper = config.load(weights, &device).map_err(model)?;
        let threads = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("local-ai-speech-{i}"))
            .build()
            .map_err(|e| LoadError::Model(e.to_string()))?;
        Ok(Self {
            whisper,
            text,
            voice,
            device,
            threads,
        })
    }

    /// The speech-to-text model's shape, for one of the catalogue's.
    pub fn config(model: &Model) -> WhisperConfig {
        if model.id == SPEECH_TO_TEXT_TINY.id {
            WhisperConfig::tiny()
        } else {
            WhisperConfig::large_v3_turbo()
        }
    }
}

/// The speech model loaded last, for as long as something uses it.
static LOADED: Mutex<Option<(&'static str, Weak<SpeechModel>)>> = Mutex::new(None);

/// The model `speech` from `folder`: the one that's loaded already when it's that one, so
/// subtitles and audiobooks hold it once and share its cores.
fn shared(folder: &Path, speech: &Model, threads: usize) -> Result<Arc<SpeechModel>, LoadError> {
    // Held while it loads: whoever else asks waits for it rather than loading it again.
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((id, model)) = &*loaded
        && *id == speech.id
        && let Some(model) = model.upgrade()
    {
        return Ok(model);
    }
    let config = SpeechModel::config(speech);
    let model = SpeechModel::load(folder, speech, &config, &VOICE_ACTIVITY, threads)?;
    let model = Arc::new(model);
    *loaded = Some((speech.id, Arc::downgrade(&model)));
    Ok(model)
}

impl Listener for SpeechModel {
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        Ok(self
            .threads
            .install(|| self.voice.probabilities(samples, &self.device))?)
    }

    fn languages(&self) -> Vec<&'static str> {
        self.whisper.language_codes()
    }

    fn language(&self, samples: &[f32]) -> anyhow::Result<usize> {
        let likely = self
            .threads
            .install(|| self.whisper.languages(samples, &self.device))?;
        Ok(likely
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(place, _)| place))
    }

    fn cues(&self, joined: &Joined, language: usize) -> anyhow::Result<Vec<Cue>> {
        let segments = self.threads.install(|| {
            self.whisper
                .segments(&joined.samples, Some(language), &self.device)
        })?;
        Ok(segments
            .iter()
            .filter_map(|segment| {
                let (start, end) = joined.placed(segment.start, segment.end);
                Cue::new(start, end, &self.text.text(&segment.tokens))
            })
            .collect())
    }
}

/// Makes subtitles for videos that have none, with the local AI and subtitles on, every half
/// hour and when asked from Tasks, reading the models from `folder` and the audio with
/// `ffmpeg`, and keeping them in `subtitles`; it waits while `transcoder` is busy.
pub async fn run(
    pool: SqlitePool,
    folder: PathBuf,
    subtitles: PathBuf,
    ffmpeg: PathBuf,
    transcoder: Arc<Transcoder>,
) {
    crate::jobs::repeat_task_after(
        "machine-subtitles",
        HOLD,
        EVERY,
        &crate::jobs::MACHINE_SUBTITLES,
        || async {
            let folder = folder.clone();
            let load = move |model: Model, threads| Ok(shared(&folder, &model, threads)?);
            let busy = || transcoder.busy();
            match make_all(&pool, &subtitles, &ffmpeg, load, busy).await {
                Ok(0) => {}
                Ok(made) => tracing::info!(made, "made subtitles for videos that had none"),
                Err(err) => tracing::warn!(
                    error = format!("{err:#}"),
                    "making subtitles for videos that had none stopped"
                ),
            }
        },
    )
    .await;
}

/// Hears audiobooks whose ebook is in the library too and matches the two, with the local AI and
/// that on, every half hour and when asked from Tasks, reading the models from `folder` and the
/// audio with `ffmpeg`; it waits while `transcoder` is busy.
pub async fn run_read_along(
    pool: SqlitePool,
    folder: PathBuf,
    ffmpeg: PathBuf,
    transcoder: Arc<Transcoder>,
) {
    crate::jobs::repeat_task_after(
        "read-along",
        HOLD,
        EVERY,
        &crate::jobs::READ_ALONG,
        || async {
            let folder = folder.clone();
            let load = move |model: Model, threads| Ok(shared(&folder, &model, threads)?);
            let busy = || transcoder.busy();
            match crate::books::read_along::make_all(&pool, &ffmpeg, load, busy).await {
                Ok(0) => {}
                Ok(made) => tracing::info!(made, "matched ebooks to their audiobooks"),
                Err(err) => tracing::warn!(
                    error = format!("{err:#}"),
                    "matching ebooks to their audiobooks stopped"
                ),
            }
        },
    )
    .await;
}

#[cfg(test)]
mod tests;
