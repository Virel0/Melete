//! Search by description with the local text encoder: a phrase becomes a vector, and the
//! titles whose vectors ([`super::vectors`]) lie nearest answer. The encoder is loaded for the
//! first search and kept while searches come, then let go after ten minutes without one, so a
//! small server doesn't hold it for nothing.

use std::collections::HashMap;
use std::path::Path;

use sqlx::SqlitePool;

use super::catalogue::{Model, TEXT_ENCODER};
use super::files::{self, State};
use crate::ai::TitleKind;

/// Who answers search by description (`MELETE_AI_SEARCH`): the local AI when it can, unless
/// an admin chose OpenRouter.
pub const SEARCH_SETTING: &str = "MELETE_AI_SEARCH";

/// The choices for [`SEARCH_SETTING`]: the first is the default.
pub const SEARCH_CHOICES: &[crate::settings::Choice] = &[
    crate::settings::Choice::new("local", "Local AI"),
    crate::settings::Choice::new("openrouter", "OpenRouter"),
];

/// Search by description on this server, holding the encoder between searches; it outlasts
/// the API being set up afresh. Nothing is loaded until a search.
pub struct Searcher {
    /// The encoder whose files must be ready and whose vectors are compared.
    model: Model,
    #[cfg(feature = "local-ai")]
    config: fn() -> helicon_models::TextEncoderConfig,
    #[cfg(feature = "local-ai")]
    held: held::Slot<super::text::TextModel>,
}

impl Default for Searcher {
    /// Melete's text encoder.
    fn default() -> Self {
        Self {
            model: TEXT_ENCODER,
            #[cfg(feature = "local-ai")]
            config: helicon_models::TextEncoderConfig::granite_107m_multilingual,
            #[cfg(feature = "local-ai")]
            held: std::sync::Arc::default(),
        }
    }
}

impl Searcher {
    /// A searcher with another encoder than Melete's, for tests.
    #[cfg(all(test, feature = "local-ai"))]
    pub fn with(model: Model, config: fn() -> helicon_models::TextEncoderConfig) -> Self {
        Self {
            model,
            config,
            held: std::sync::Arc::default(),
        }
    }

    /// Whether search by description answers here, the models being in `folder`: in a build
    /// with the local AI, turned on, not handed to OpenRouter, and with the text encoder's
    /// files ready.
    ///
    /// # Errors
    ///
    /// When the settings can't be read.
    pub async fn answers(&self, pool: &SqlitePool, folder: &Path) -> sqlx::Result<bool> {
        if !super::BUILT || !super::on(pool).await? {
            return Ok(false);
        }
        let chosen = crate::settings::value(pool, SEARCH_SETTING).await?;
        if chosen.as_deref() == Some("openrouter") {
            return Ok(false);
        }
        Ok(ready(folder, self.model).await)
    }

    /// The encoder whose files must be ready.
    pub fn model(&self) -> Model {
        self.model
    }

    /// Whether the encoder's files in `folder` are all the catalogue's.
    pub async fn encoder_ready(&self, folder: &Path) -> bool {
        ready(folder, self.model).await
    }

    /// The encoder, held between uses as for searches, loaded from `folder` if it isn't held.
    ///
    /// # Errors
    ///
    /// When it can't be loaded.
    #[cfg(feature = "local-ai")]
    pub async fn encoder(
        &self,
        pool: &SqlitePool,
        folder: &Path,
    ) -> anyhow::Result<std::sync::Arc<super::text::TextModel>> {
        let (folder, model, config) = (folder.to_path_buf(), self.model, self.config);
        held::model(&self.held, pool, move |threads| {
            Ok(super::text::TextModel::load(
                &folder,
                &model,
                &config(),
                threads,
            )?)
        })
        .await
    }

    /// How near each title of `kind` with a vector from the encoder is to `phrase`, by TMDB
    /// id: from -1 to 1, higher nearer. The encoder is loaded from `folder` if it isn't held.
    ///
    /// # Errors
    ///
    /// When the encoder can't be loaded or run, or the vectors can't be read; always in a
    /// build without the local AI.
    pub async fn nearness(
        &self,
        pool: &SqlitePool,
        folder: &Path,
        kind: TitleKind,
        phrase: &str,
    ) -> anyhow::Result<HashMap<i64, f32>> {
        #[cfg(feature = "local-ai")]
        {
            let model = self.encoder(pool, folder).await?;
            let phrase = phrase.to_owned();
            let started = std::time::Instant::now();
            let wanted = tokio::task::spawn_blocking(move || model.embed_phrase(&phrase)).await??;
            let (task, took) = (super::timings::Task::Search, started.elapsed());
            super::timings::note(pool, self.model.id, task, 1, took).await?;
            let sql = match kind {
                TitleKind::Movie => {
                    "SELECT tmdb_id, vector FROM tmdb_movie_vectors WHERE model = ?"
                }
                TitleKind::Series => {
                    "SELECT tmdb_id, vector FROM tmdb_series_vectors WHERE model = ?"
                }
            };
            let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(sql)
                .bind(self.model.id)
                .fetch_all(pool)
                .await?;
            Ok(rows
                .into_iter()
                .filter_map(|(id, blob)| {
                    let vector = super::vectors::from_blob(&blob)?;
                    Some((id, dot(&wanted, &vector)?))
                })
                .collect())
        }
        #[cfg(not(feature = "local-ai"))]
        {
            let _ = (pool, folder, kind, phrase, self.model);
            anyhow::bail!("this build has no local AI")
        }
    }

    /// Whether the encoder is loaded now, for tests.
    #[cfg(all(test, feature = "local-ai"))]
    pub async fn holds(&self) -> bool {
        self.held.lock().await.is_some()
    }
}

/// Whether every file of `model` in `folder` is the catalogue's.
pub async fn ready(folder: &Path, model: Model) -> bool {
    let folder = folder.to_path_buf();
    let checked = tokio::task::spawn_blocking(move || files::check(&folder, &model))
        .await
        .unwrap_or_default();
    !checked.is_empty() && files::model_state(&checked) == State::Ready
}

/// The dot product of two vectors of one width (their likeness, both being unit length).
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "used only by the local AI")
)]
pub(super) fn dot(a: &[f32], b: &[f32]) -> Option<f32> {
    (a.len() == b.len()).then(|| a.iter().zip(b).map(|(x, y)| x * y).sum())
}

/// A model loaded for the first request, kept while requests come, and let go after ten
/// minutes without one.
#[cfg(feature = "local-ai")]
pub(super) mod held {
    use std::sync::{Arc, Weak};
    use std::time::Instant;

    use sqlx::SqlitePool;
    use tokio::sync::Mutex;

    /// How long a model is kept after it was last asked for.
    pub const IDLE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

    /// A loaded model and when it was last asked for.
    pub struct Held<T> {
        model: Arc<T>,
        used: Instant,
    }

    /// Where a model is held, when it is.
    pub type Slot<T> = Arc<Mutex<Option<Held<T>>>>;

    /// The model in `slot`, else the one `load` makes (given the thread count); noted as used
    /// now. One loaded here is let go [`IDLE`] after it was last used.
    pub async fn model<T, L>(slot: &Slot<T>, pool: &SqlitePool, load: L) -> anyhow::Result<Arc<T>>
    where
        T: Send + Sync + 'static,
        L: FnOnce(usize) -> anyhow::Result<T> + Send + 'static,
    {
        let mut held = slot.lock().await;
        if let Some(held) = held.as_mut() {
            held.used = Instant::now();
            return Ok(held.model.clone());
        }
        let threads = super::super::threads(pool).await?;
        let loaded = Arc::new(tokio::task::spawn_blocking(move || load(threads)).await??);
        *held = Some(Held {
            model: loaded.clone(),
            used: Instant::now(),
        });
        tokio::spawn(let_go_when_idle(Arc::downgrade(slot)));
        Ok(loaded)
    }

    /// Lets the model in `slot` go once it has gone [`IDLE`] unused; ends then, or when
    /// what holds it is gone.
    async fn let_go_when_idle<T>(slot: Weak<Mutex<Option<Held<T>>>>) {
        loop {
            tokio::time::sleep(IDLE / 10).await;
            let Some(slot) = slot.upgrade() else {
                return;
            };
            let mut held = slot.lock().await;
            match held.as_ref() {
                None => return,
                Some(h) if h.used.elapsed() >= IDLE => {
                    *held = None;
                    return;
                }
                Some(_) => {}
            }
        }
    }
}
