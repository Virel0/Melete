//! What `GET /api/v1/ai` says of each AI feature: whether it can be asked for now, and which
//! engine answers it, the local AI on this server or OpenRouter outside it. Each feature picks
//! its engine as its own route does: the local AI first wherever it answers, OpenRouter only
//! when an admin handed the feature to it or the local AI can't answer, and neither when
//! neither can. A feature is said to be on only when it will answer: the local AI's when its
//! settings ask for it and its models' files are ready, OpenRouter's when its key is set. Each
//! also says whether a device may keep its models and answer it there (`device`).
//! Nothing outside the server is asked.

use std::path::Path;

use super::*;
use crate::local_ai::catalogue::{Model, TRANSLATORS, VOICE_ACTIVITY};
use crate::local_ai::search::ready;

/// The engine that answers a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Engine {
    /// The local AI, on this server.
    Local,
    /// OpenRouter, outside it.
    Openrouter,
}

impl Engine {
    fn name(self) -> &'static str {
        match self {
            Engine::Local => "local",
            Engine::Openrouter => "openrouter",
        }
    }
}

/// Where the local AI stands on picks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LocalPicks {
    /// Not asked of it: off, not in this build, or handed to OpenRouter.
    #[default]
    NotAsked,
    /// Asked of it, but it has no vectors to pick from and no encoder to make them, so none
    /// will come (and picks don't go to OpenRouter instead).
    Stuck,
    /// Asked of it, with vectors or the encoder to make them.
    Answers,
}

/// What decides each feature's engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Facts {
    /// OpenRouter is set up: its key is set.
    pub openrouter: bool,
    /// AI picks are on (`MELETE_AI_PICKS`), which OpenRouter's picks need.
    pub ai_picks: bool,
    /// The local AI answers search by description.
    pub search: bool,
    /// The local AI answers music by a sentence.
    pub music_search: bool,
    /// The local AI answers mixes from a mood.
    pub mixes: bool,
    /// The local AI and picks.
    pub picks: LocalPicks,
    /// The local AI answers search by sound.
    pub sound: bool,
    /// The language pairs the local AI translates subtitles in now: each language read, with
    /// those it writes. Empty when translation is off.
    pub translation: Vec<(&'static str, Vec<&'static str>)>,
    /// The local AI makes subtitles from speech.
    pub speech: bool,
    /// The features a device may keep the models for and answer itself, by key
    /// (`crate::local_ai::on_device`).
    pub device: Vec<&'static str>,
}

/// The engine of each feature, by its key in the answer, in a fixed order.
pub(super) fn engines(facts: &Facts) -> Vec<(&'static str, Option<Engine>)> {
    let either = |here: bool, outside: bool| {
        if here {
            Some(Engine::Local)
        } else if outside {
            Some(Engine::Openrouter)
        } else {
            None
        }
    };
    let picks = match facts.picks {
        LocalPicks::Answers => Some(Engine::Local),
        LocalPicks::Stuck => None,
        LocalPicks::NotAsked => either(false, facts.openrouter && facts.ai_picks),
    };
    let only_here = |here: bool| here.then_some(Engine::Local);
    vec![
        ("search", either(facts.search, facts.openrouter)),
        ("music_search", either(facts.music_search, facts.openrouter)),
        ("mixes", either(facts.mixes, facts.openrouter)),
        ("picks", picks),
        ("sound_search", only_here(facts.sound)),
        (
            "subtitle_translation",
            only_here(!facts.translation.is_empty()),
        ),
        ("speech_subtitles", only_here(facts.speech)),
    ]
}

/// The answer to `GET /api/v1/ai` as `facts` stand. `enabled` keeps its first meaning: finding
/// by description, music by a sentence or mixes can be asked for.
pub(super) fn answer(facts: &Facts) -> Value {
    let engines = engines(facts);
    let on = |key: &str| engines.iter().any(|(k, e)| *k == key && e.is_some());
    let enabled = on("search") || on("music_search") || on("mixes");
    let mut features = serde_json::Map::new();
    for (key, engine) in &engines {
        let mut feature = json!({
            "available": engine.is_some(),
            "engine": engine.map(Engine::name),
            "device": facts.device.contains(key),
        });
        if *key == "subtitle_translation" {
            let pairs: Vec<Value> = facts
                .translation
                .iter()
                .map(|(from, to)| json!({ "from": from, "to": to }))
                .collect();
            feature["pairs"] = json!(pairs);
        }
        features.insert((*key).to_owned(), feature);
    }
    json!({
        "enabled": enabled,
        "sound_search": on("sound_search"),
        "features": features,
    })
}

/// The facts as the settings stand, with the models in `state`'s folder.
pub(super) async fn facts(state: &AiState) -> sqlx::Result<Facts> {
    let (pool, models) = (&state.pool, state.models.as_path());
    let local = crate::local_ai::BUILT && crate::local_ai::on(pool).await?;
    let picks = if !crate::local_ai::taste::answers(pool).await? {
        LocalPicks::NotAsked
    } else if crate::local_ai::vectors::progress(pool).await?.embedded > 0
        || state.local.encoder_ready(models).await
    {
        LocalPicks::Answers
    } else {
        LocalPicks::Stuck
    };
    // Music by a sentence is read by the mix-rules head, so it goes where mixes go.
    let mixes = state.mixer.answers(&state.local, pool, models).await?;
    Ok(Facts {
        openrouter: state.client.is_some(),
        ai_picks: crate::ai_picks::on(pool).await?,
        search: state.local.answers(pool, models).await?,
        music_search: mixes,
        mixes,
        picks,
        sound: state.sound.answers(pool, models).await?,
        translation: if local && crate::local_ai::translating::on(pool).await? {
            translation_pairs(models).await
        } else {
            Vec::new()
        },
        speech: local && speech_ready(pool, models).await?,
        device: crate::local_ai::on_device::offered(pool, (&state.local, &state.mixer), models)
            .await?
            .iter()
            .map(|o| o.feature)
            .collect(),
    })
}

/// The pairs whose translation model's files are ready in `folder`.
async fn translation_pairs(folder: &Path) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut models = Vec::new();
    for model in &TRANSLATORS {
        if ready(folder, *model).await {
            models.push(model);
        }
    }
    pairs(&models)
}

/// `models`' language pairs, by the language each reads, both in alphabetical order.
pub(super) fn pairs(models: &[&Model]) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut pairs: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    for model in models {
        let Some((from, to)) = model
            .id
            .strip_prefix("translation-")
            .and_then(|pair| pair.strip_suffix("-1"))
            .and_then(|pair| pair.split_once('-'))
        else {
            continue;
        };
        match pairs.iter_mut().find(|(f, _)| *f == from) {
            Some((_, into)) if !into.contains(&to) => into.push(to),
            Some(_) => {}
            None => pairs.push((from, vec![to])),
        }
    }
    pairs.sort_unstable();
    for (_, into) in &mut pairs {
        into.sort_unstable();
    }
    pairs
}

/// Whether subtitles are made from speech: a model chosen, and its files and voice activity's
/// ready in `folder`.
async fn speech_ready(pool: &SqlitePool, folder: &Path) -> sqlx::Result<bool> {
    let chosen =
        crate::settings::value(pool, crate::local_ai::subtitles::SUBTITLES_SETTING).await?;
    Ok(
        match crate::local_ai::subtitles::chosen_model(chosen.as_deref()) {
            Some(model) => ready(folder, model).await && ready(folder, VOICE_ACTIVITY).await,
            None => false,
        },
    )
}

#[cfg(test)]
mod tests;
