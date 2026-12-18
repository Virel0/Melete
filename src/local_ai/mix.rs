//! Mixes from a mood with the local AI: the mix-rules head reads the text encoder's vector of
//! the description against the vectors of the library's genre names, and says which genres fit,
//! what song length and which part of the listening history it asks for. Those become rules in
//! Aoide's smart-playlist format, the same answer OpenRouter's mix gives, with nothing sent
//! anywhere. Years come from the words themselves ([`super::phrase::years`]), which read a
//! decade or a year as well as the head does, and so does a song length stated in so many words
//! ([`super::phrase::minutes`]), which the head sometimes reads the wrong way round. The head
//! finds no names of artists or albums.
//!
//! The head is loaded by the first mix and kept, being small; the encoder is search's, held
//! and let go as for searches. Each genre name's vector is kept once made.

use std::path::Path;

use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::catalogue::{MIX_RULES, Model};
use super::search::{self, Searcher};
use crate::ai::Mix;
use crate::aoide::smart::Rules;

/// Who turns a mood into a mix's rules (`MELETE_AI_MIX_BY`): the local AI while it's on and
/// its files are ready, unless an admin chose OpenRouter. Its choices are search's.
pub const MIX_SETTING: &str = "MELETE_AI_MIX_BY";

/// How many songs a mix holds, as OpenRouter is asked to choose (25 to 50).
pub const LIMIT: i64 = 40;

/// The most genres a mix of genres alone is any of.
pub const MOST_GENRES: usize = 3;

/// A limit on each song's length, in whole minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    /// Shorter than this.
    Under(u32),
    /// Longer than this.
    Over(u32),
}

/// Which part of the listening history a mix draws on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum History {
    /// The songs the listener likes.
    Favourites,
    /// Songs played only a few times.
    RarelyPlayed,
    /// Songs not played in the last six months.
    NotLately,
    /// Songs never played.
    NeverPlayed,
}

/// What the head read from a description.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// The library's genres that fit, as it spells them, likeliest first.
    pub genres: Vec<String>,
    /// A limit on each song's length, when one was asked for.
    pub length: Option<Length>,
    /// The part of the listening history asked for, when one was.
    pub history: Option<History>,
}

/// What [`rules`] says when nothing could be read: no genre, years, length or history.
pub const NOTHING_READ: &str = "Nothing in the description could be read as a rule.";

/// `asked`, with the years and any song length `description` names, as a mix: rules every app
/// can run, checked as Melete checks a smart playlist's, and no names. A rule that fails the
/// check is left out with its reason, never kept to match nothing. When no rule is left the mix
/// has none, and says why, rather than being every song.
pub fn rules(asked: &Asked, description: &str) -> Mix {
    let mut others = Vec::new();
    let (from, to) = super::phrase::years(description);
    if let Some(from) = from {
        others.push(json!({ "field": "year", "op": "greaterThan", "value": from - 1 }));
    }
    if let Some(to) = to {
        others.push(json!({ "field": "year", "op": "lessThan", "value": to + 1 }));
    }
    others.extend(length_rules(asked.length, description));
    others.extend(asked.history.map(history_rule));
    let (any, mut wanted) = genre_rules(&asked.genres, !others.is_empty());
    wanted.extend(others);
    let mut mix = Mix::default();
    let mut kept = Vec::new();
    for rule in wanted {
        match Rules::from_json(&json!({ "match": "all", "rules": [&rule] })) {
            Ok(_) => kept.push(rule),
            Err(why) => mix.rejected.push(why.to_string()),
        }
    }
    if kept.is_empty() {
        mix.rejected.push(NOTHING_READ.to_owned());
        return mix;
    }
    let set = json!({ "match": if any { "any" } else { "all" }, "limit": LIMIT, "rules": kept });
    match Rules::from_json(&set) {
        Ok(_) => mix.rules = Some(set),
        Err(why) => mix.rejected.push(why.to_string()),
    }
    mix
}

/// The song-length rules: those `description` states in so many words
/// ([`super::phrase::minutes`]: at most is shorter than, at least is longer than), else the
/// head's.
fn length_rules(head: Option<Length>, description: &str) -> Vec<Value> {
    let rule = |op: &str, minutes: i64| json!({ "field": "duration_ms", "op": op, "value": minutes.saturating_mul(60_000) });
    let (shortest, longest) = super::phrase::minutes(description);
    if shortest.is_some() || longest.is_some() {
        let over = shortest.map(|m| rule("greaterThan", m));
        return over
            .into_iter()
            .chain(longest.map(|m| rule("lessThan", m)))
            .collect();
    }
    match head {
        Some(Length::Under(m)) => vec![rule("lessThan", i64::from(m))],
        Some(Length::Over(m)) => vec![rule("greaterThan", i64::from(m))],
        None => Vec::new(),
    }
}

/// The rule for a part of the listening history.
fn history_rule(history: History) -> Value {
    match history {
        History::Favourites => json!({ "field": "liked", "op": "is", "value": true }),
        History::RarelyPlayed => json!({ "field": "play_count", "op": "lessThan", "value": 3 }),
        History::NotLately => {
            json!({ "field": "last_played", "op": "notInTheLast", "value": "-6m" })
        }
        History::NeverPlayed => json!({ "field": "play_count", "op": "is", "value": 0 }),
    }
}

/// Whether a mix of `genres` (likeliest first) matches any of its rules, and its genre rules.
/// Alone, the genres are any of up to [`MOST_GENRES`]. Beside other rules every rule must
/// hold, and a rule set can't group "any of these genres and the rest", so only the likeliest
/// genre is kept.
fn genre_rules(genres: &[String], with_others: bool) -> (bool, Vec<Value>) {
    let rule = |genre: &String| json!({ "field": "genre", "op": "is", "value": genre });
    if with_others || genres.is_empty() {
        return (false, genres.first().map(rule).into_iter().collect());
    }
    (true, genres.iter().take(MOST_GENRES).map(rule).collect())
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
#[cfg(all(test, feature = "local-ai"))]
pub use reading::asked;

#[cfg(test)]
mod tests;
