//! Mixes from a mood with the local AI: the mix-rules head reads the text encoder's vector of
//! the description against the vectors of the library's genre names, and says which genres fit,
//! what song length and which part of the listening history it asks for. Those become rules in
//! Aoide's smart-playlist format, the same answer OpenRouter's mix gives, with nothing sent
//! anywhere. Turning a reading and the description's own words into rules is Helicon's shared
//! answer (`helicon_answers::mix`), which a device answering offline runs too; Melete checks
//! each rule as it checks a smart playlist's.
//!
//! The head is loaded by the first mix and kept, being small; the encoder is search's, held
//! and let go as for searches. Each genre name's vector is kept once made.

use std::path::Path;

pub use helicon_answers::mix::Asked;
#[cfg(all(test, feature = "local-ai"))]
pub use helicon_answers::mix::asked;
use sqlx::SqlitePool;

use super::catalogue::{MIX_RULES, Model};
use super::search::{self, Searcher};
use crate::ai::Mix;
use crate::aoide::smart::Rules;

/// Who turns a mood into a mix's rules (`MELETE_AI_MIX_BY`): the local AI while it's on and
/// its files are ready, unless an admin chose OpenRouter. Its choices are search's.
pub const MIX_SETTING: &str = "MELETE_AI_MIX_BY";

/// `asked`, with the years and any song length `description` names, as a mix
/// (`helicon_answers::mix::rules`), each rule and the whole set checked as Melete checks a
/// smart playlist's: one that fails is left out with its reason.
pub fn rules(asked: &Asked, description: &str) -> Mix {
    helicon_answers::mix::rules(asked, description, |set| {
        Rules::from_json(set)
            .map(|_| ())
            .map_err(|why| why.to_string())
    })
}

/// Mixes from a mood on this server, keeping the head and the genre names' vectors between
/// mixes; it outlasts the API being set up afresh. Nothing is loaded until a mix.
pub struct Mixer {
    /// The head whose files must be ready.
    model: Model,
    #[cfg(feature = "local-ai")]
    held: std::sync::Arc<tokio::sync::Mutex<Option<reading::Held>>>,
}

impl Default for Mixer {
    /// Melete's mix-rules head.
    fn default() -> Self {
        Self {
            model: MIX_RULES,
            #[cfg(feature = "local-ai")]
            held: std::sync::Arc::default(),
        }
    }
}

impl Mixer {
    /// A mixer with another head than Melete's, for tests.
    #[cfg(all(test, feature = "local-ai"))]
    pub fn with(model: Model) -> Self {
        Self {
            model,
            held: std::sync::Arc::default(),
        }
    }

    /// The head whose files must be ready.
    pub fn model(&self) -> Model {
        self.model
    }

    /// Whether mixes are made here, the models being in `folder`: in a build with the local
    /// AI, turned on, not handed to OpenRouter, and with the files of `searcher`'s encoder and
    /// of the head ready.
    ///
    /// # Errors
    ///
    /// When the settings can't be read.
    pub async fn answers(
        &self,
        searcher: &Searcher,
        pool: &SqlitePool,
        folder: &Path,
    ) -> sqlx::Result<bool> {
        if !super::BUILT || !super::on(pool).await? {
            return Ok(false);
        }
        let chosen = crate::settings::value(pool, MIX_SETTING).await?;
        if chosen.as_deref() == Some("openrouter") {
            return Ok(false);
        }
        Ok(searcher.encoder_ready(folder).await && search::ready(folder, self.model).await)
    }

    /// `description` as a mix over a library whose genres are `genres`, read here with
    /// `searcher`'s encoder and the head from `folder`.
    ///
    /// # Errors
    ///
    /// When the encoder or the head can't be loaded or run; always in a build without the
    /// local AI.
    pub async fn mix(
        &self,
        searcher: &Searcher,
        pool: &SqlitePool,
        folder: &Path,
        description: &str,
        genres: &[String],
    ) -> anyhow::Result<Mix> {
        let asked = self
            .read(searcher, pool, folder, description, genres)
            .await?;
        Ok(rules(&asked, description))
    }

    /// What the head reads of `description` over a library whose genres are `genres`, with
    /// `searcher`'s encoder and the head from `folder`: the genres that fit, and any song length
    /// or part of the listening history asked for.
    ///
    /// # Errors
    ///
    /// When the encoder or the head can't be loaded or run; always in a build without the
    /// local AI.
    pub async fn read(
        &self,
        searcher: &Searcher,
        pool: &SqlitePool,
        folder: &Path,
        description: &str,
        genres: &[String],
    ) -> anyhow::Result<Asked> {
        #[cfg(feature = "local-ai")]
        {
            reading::read(
                &self.held,
                self.model,
                (searcher, pool, folder),
                description,
                genres,
            )
            .await
        }
        #[cfg(not(feature = "local-ai"))]
        {
            let _ = (searcher, pool, folder, description, genres, self.model);
            anyhow::bail!("this build has no local AI")
        }
    }
}

#[cfg(feature = "local-ai")]
mod reading;

#[cfg(test)]
mod tests;
