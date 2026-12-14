//! A translation model, made from the checked files of the models folder and run on the CPU
//! on a few threads of its own, and the background task that runs it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use burn::tensor::Device;
use helicon_models::translation::text::Text;
use helicon_models::translation::{Search, Translator, TranslatorConfig};
use sqlx::SqlitePool;

use super::super::catalogue::Model;
use super::super::files::read_checked;
use super::super::text::LoadError;
use super::{Translates, translate_all};
use crate::transcode::Transcoder;

/// The most tokens an OPUS-MT model reads or writes.
const LONGEST: usize = 512;
/// The beams searched, as the publisher's generation config asks for most pairs.
const BEAMS: usize = 4;

/// How often waiting translations are looked for, besides when one is asked for.
const EVERY: Duration = Duration::from_secs(30 * 60);
/// How long after the server starts the first look waits.
const HOLD: Duration = Duration::from_secs(60);

/// An OPUS-MT pair, ready to translate.
pub struct OpusModel {
    translator: Translator,
    text: Text,
    device: Device,
    threads: rayon::ThreadPool,
}

impl OpusModel {
    /// The pair `model` lists (its weights, its source language's SentencePiece model and its
    /// vocabulary), made from its files in `folder`, each checked first, running on at most
    /// `threads` cores.
    ///
    /// # Errors
    ///
    /// When a file isn't the catalogue's, or the model can't be made from them.
    pub fn load(folder: &Path, model: &Model, threads: usize) -> Result<Self, LoadError> {
        let failed = |e: helicon_models::Error| LoadError::Model(e.to_string());
        let mut files = model.files.iter().take(3).map(|file| {
            read_checked(folder, file).map_err(|state| LoadError::File(file.name, state))
        });
        let (Some(weights), Some(spm), Some(vocab)) = (files.next(), files.next(), files.next())
        else {
            return Err(LoadError::Model(
                "the catalogue lists no weights, SentencePiece model or vocabulary".to_owned(),
            ));
        };
        let (weights, spm, vocab) = (weights?, spm?, vocab?);
        let text = Text::from_files(&spm, &vocab, LONGEST).map_err(failed)?;
        let device = Device::flex();
        let translator = TranslatorConfig::opus_mt(text.vocab_size())
            .load(weights, &device)
            .map_err(failed)?;
        let threads = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("local-ai-translation-{i}"))
            .build()
            .map_err(|e| LoadError::Model(e.to_string()))?;
        Ok(Self {
            translator,
            text,
            device,
            threads,
        })
    }
}

impl Translates for OpusModel {
    fn line(&self, text: &str) -> anyhow::Result<String> {
        let source = self.text.source_ids(text);
        let search = Search {
            beams: BEAMS,
            longest: LONGEST,
        };
        let written = self
            .threads
            .install(|| {
                self.translator
                    .translate_beams(&source, search, &self.device)
            })
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(self.text.text(&written))
    }
}

/// Translates the subtitles people asked for, when asked and every half hour, with the models
/// in `folder`, keeping them in `subtitles`; it waits while `transcoder` is busy.
pub async fn run(
    pool: SqlitePool,
    folder: PathBuf,
    subtitles: PathBuf,
    transcoder: Arc<Transcoder>,
) {
    crate::jobs::repeat_task_after(
        "machine-translations",
        HOLD,
        EVERY,
        &crate::jobs::MACHINE_TRANSLATIONS,
        || async {
            let folder = folder.clone();
            let load = move |model: Model, threads| Ok(OpusModel::load(&folder, &model, threads)?);
            let busy = || transcoder.busy();
            match translate_all(&pool, &subtitles, load, busy).await {
                Ok(0) => {}
                Ok(made) => tracing::info!(made, "translated subtitles people asked for"),
                Err(err) => {
                    tracing::warn!(error = format!("{err:#}"), "translating subtitles stopped")
                }
            }
        },
    )
    .await;
}
