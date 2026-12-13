//! The sound encoder, the audio half of CLAP, made from the checked files of the models folder
//! and run on the CPU on a few threads of its own. And the background task that reads
//! tracks with it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use burn::tensor::Device;
use helicon_models::SoundEncoder;
use sqlx::SqlitePool;

use super::super::catalogue::{Model, SOUND_ENCODER};
use super::super::files::read_checked;
use super::super::text::LoadError;
use super::making::{Hearer, embed_all};
use crate::transcode::Transcoder;

/// How often the music is looked over for tracks to read, besides when asked.
const EVERY: Duration = Duration::from_secs(30 * 60);
/// How long after the server starts the first look waits.
const HOLD: Duration = Duration::from_secs(4 * 60);

/// Every file of `model` in `folder`, each checked, in the catalogue's order.
fn read_all(folder: &Path, model: &Model) -> Result<Vec<Vec<u8>>, LoadError> {
    model
        .files
        .iter()
        .map(|file| read_checked(folder, file).map_err(|state| LoadError::File(file.name, state)))
        .collect()
}

/// A pool of `threads` threads named `name`.
fn pool(threads: usize, name: &'static str) -> Result<rayon::ThreadPool, LoadError> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .thread_name(move |i| format!("{name}-{i}"))
        .build()
        .map_err(|e| LoadError::Model(e.to_string()))
}

/// The sound encoder, ready to read music.
pub struct SoundModel {
    encoder: SoundEncoder,
    device: Device,
    threads: rayon::ThreadPool,
}

impl SoundModel {
    /// The encoder made from `model`'s files in `folder` (its weights first), each checked
    /// first, running on at most `threads` cores.
    ///
    /// # Errors
    ///
    /// When a file isn't the catalogue's, or the model can't be made from them.
    pub fn load(folder: &Path, model: &Model, threads: usize) -> Result<Self, LoadError> {
        let weights = read_all(folder, model)?
            .into_iter()
            .next()
            .unwrap_or_default();
        let device = Device::flex();
        let encoder =
            SoundEncoder::load(weights, &device).map_err(|e| LoadError::Model(e.to_string()))?;
        Ok(Self {
            encoder,
            device,
            threads: pool(threads, "local-ai-sound")?,
        })
    }
}

impl Hearer for SoundModel {
    fn embed(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        Ok(self
            .threads
            .install(|| self.encoder.embed(samples, &self.device))?)
    }
}

/// Reads the music for search by sound, with it and the local AI on, every half hour and when
/// asked from Tasks, reading the model from `folder` and the audio with `ffmpeg`; it waits
/// while `transcoder` is busy.
pub async fn run(pool: SqlitePool, folder: PathBuf, ffmpeg: PathBuf, transcoder: Arc<Transcoder>) {
    crate::jobs::repeat_task_after(
        "sound-vectors",
        HOLD,
        EVERY,
        &crate::jobs::SOUND_VECTORS,
        || async {
            let folder = folder.clone();
            let load = move |threads| Ok(SoundModel::load(&folder, &SOUND_ENCODER, threads)?);
            let busy = || transcoder.busy();
            match embed_all(&pool, &ffmpeg, &SOUND_ENCODER, load, busy).await {
                Ok(0) => {}
                Ok(made) => tracing::info!(made, "read tracks for search by sound"),
                Err(err) => tracing::warn!(
                    error = format!("{err:#}"),
                    "reading tracks for search by sound stopped"
                ),
            }
        },
    )
    .await;
}

#[cfg(test)]
mod tests;
