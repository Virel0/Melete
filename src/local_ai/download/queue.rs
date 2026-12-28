//! The model downloads an admin started: one file at a time, in the order asked, with how far
//! the current one is, for the Local AI page. Kept in memory only; a restart forgets the queue,
//! and a file cut short is resumed when it's asked for again.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use sqlx::SqlitePool;

use super::super::catalogue::{
    DESCRIPTION_ENCODER, File, MIX_RULES, Model, SOUND_ENCODER, TEXT_ENCODER, TRANSLATORS,
    VOICE_ACTIVITY,
};
use super::{Client, Source};
use crate::local_ai::files::{self, State};

/// How the downloads stand.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    /// The file being downloaded, and how much of it is here.
    pub current: Option<Current>,
    /// The files waiting, in the order they'll be downloaded.
    pub waiting: Vec<&'static str>,
    /// The files downloaded and checked since the server started, or found already in place.
    pub done: Vec<&'static str>,
    /// The files that failed since the server started, and why; asking again tries again.
    pub failed: Vec<Failure>,
}

/// The file being downloaded.
#[derive(Debug, Clone, Serialize)]
pub struct Current {
    pub name: &'static str,
    /// How many of its bytes are here.
    pub bytes: u64,
    /// Its listed size.
    pub of: u64,
}

/// A file that couldn't be downloaded.
#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    pub name: &'static str,
    pub error: String,
}

#[derive(Default)]
struct Inner {
    status: Status,
    queue: VecDeque<File>,
    running: bool,
}

/// The downloads, kept while the API is set up afresh.
#[derive(Default)]
pub struct Downloads {
    source: Source,
    inner: Mutex<Inner>,
}

impl Downloads {
    /// Downloads from `source` rather than Helicon's release, for tests.
    #[cfg(test)]
    pub fn with_source(source: Source) -> Self {
        Self {
            source,
            inner: Mutex::default(),
        }
    }

    /// How they stand now.
    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    /// Adds `wanted` to the queue, those not already in it, and starts downloading into
    /// `folder` unless it's already under way. Before each file, downloading must still be on
    /// in `pool`'s settings; turned off, the queue is dropped. Returns how many were added.
    pub fn start(self: &Arc<Self>, pool: SqlitePool, folder: PathBuf, wanted: &[File]) -> usize {
        let mut inner = self.lock();
        let mut added = 0;
        for file in wanted {
            let current = inner.status.current.as_ref().map(|c| c.name);
            if current != Some(file.name) && !inner.queue.iter().any(|f| f.name == file.name) {
                inner.queue.push_back(*file);
                inner.status.failed.retain(|f| f.name != file.name);
                inner.status.done.retain(|name| *name != file.name);
                added += 1;
            }
        }
        inner.status.waiting = inner.queue.iter().map(|f| f.name).collect();
        if !inner.running && !inner.queue.is_empty() {
            inner.running = true;
            tokio::spawn(self.clone().run(pool, folder));
        }
        added
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the next file off the queue, as the current one; none when it's empty or
    /// downloading was turned off.
    fn next(&self, allowed: bool) -> Option<File> {
        let mut inner = self.lock();
        if !allowed {
            inner.queue.clear();
        }
        let file = inner.queue.pop_front();
        inner.status.waiting = inner.queue.iter().map(|f| f.name).collect();
        inner.status.current = file.map(|f| Current {
            name: f.name,
            bytes: 0,
            of: f.bytes,
        });
        if file.is_none() {
            inner.running = false;
        }
        file
    }

    fn finished(&self, file: &File, outcome: anyhow::Result<()>) {
        let mut inner = self.lock();
        inner.status.current = None;
        match outcome {
            Ok(()) => inner.status.done.push(file.name),
            Err(err) => {
                let error = format!("{err:#}");
                tracing::warn!(file = file.name, error, "model download failed");
                inner.status.failed.push(Failure {
                    name: file.name,
                    error,
                });
            }
        }
    }

    async fn run(self: Arc<Self>, pool: SqlitePool, folder: PathBuf) {
        let client = Client::new(self.source.clone());
        loop {
            let allowed = super::on(&pool).await.unwrap_or(false);
            let Some(file) = self.next(allowed) else {
                return;
            };
            let outcome = match &client {
                Err(err) => Err(anyhow::anyhow!("{err:#}")),
                Ok(client) => self.one(client, &folder, &file).await,
            };
            self.finished(&file, outcome);
        }
    }

    /// Downloads `file` unless the one in `folder` is already the catalogue's.
    async fn one(
        &self,
        client: &Client,
        folder: &std::path::Path,
        file: &File,
    ) -> anyhow::Result<()> {
        let there = {
            let (folder, file) = (folder.to_path_buf(), *file);
            tokio::task::spawn_blocking(move || files::check_file(&folder, &file)).await?
        };
        if there == State::Ready {
            return Ok(());
        }
        client
            .fetch(folder, file, |bytes| {
                if let Some(current) = self.lock().status.current.as_mut() {
                    current.bytes = bytes;
                }
            })
            .await?;
        tracing::info!(file = file.name, "model file downloaded and checked");
        Ok(())
    }
}

/// The models the local AI's features that are turned on need: none while it's off; the text
/// encoder for titles' vectors; the mix-rules head unless mixes go to OpenRouter; the chosen
/// speech-to-text model and voice activity for subtitles; both sound encoders for search by
/// sound; and every translation pair for translation.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn needed(pool: &SqlitePool) -> sqlx::Result<Vec<Model>> {
    use crate::local_ai::{mix, sound, subtitles, translating};
    if !crate::local_ai::on(pool).await? {
        return Ok(Vec::new());
    }
    let mut models = vec![TEXT_ENCODER];
    let mixes = crate::settings::value(pool, mix::MIX_SETTING).await?;
    if mixes.as_deref() != Some("openrouter") {
        models.push(MIX_RULES);
    }
    let speech = crate::settings::value(pool, subtitles::SUBTITLES_SETTING).await?;
    if let Some(model) = subtitles::chosen_model(speech.as_deref()) {
        models.extend([model, VOICE_ACTIVITY]);
    }
    if let Some(model) = crate::books::read_along::wanted(pool).await? {
        for model in [model, VOICE_ACTIVITY] {
            if !models.iter().any(|m| m.id == model.id) {
                models.push(model);
            }
        }
    }
    if sound::on(pool).await? {
        models.extend([SOUND_ENCODER, DESCRIPTION_ENCODER]);
    }
    if translating::on(pool).await? {
        models.extend(TRANSLATORS);
    }
    Ok(models)
}

/// Every file of `models`, each once, in order.
pub fn files_of(models: &[Model]) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    for file in models.iter().flat_map(|m| m.files.iter()) {
        if !files.iter().any(|f| f.name == file.name) {
            files.push(*file);
        }
    }
    files
}
