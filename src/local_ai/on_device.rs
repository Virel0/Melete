//! Models the apps may keep on a device (`docs/ON-DEVICE-AI.md`), so mixes from a mood and music
//! by a sentence still answer there without a connection. Off by default
//! (`MELETE_LOCAL_AI_ON_DEVICE`). Turned on, a feature is offered only while this server's own
//! local AI answers it, with its models' files present and checked: the text encoder and the
//! mix-rules model, for both. A device gets them from this server alone, signed in; nothing is
//! fetched from outside for it, and no library data goes with them.

use std::path::Path;

use sqlx::SqlitePool;

use super::catalogue::{File, Model};
use super::mix::Mixer;
use super::search::Searcher;

/// Whether devices may keep the models (`MELETE_LOCAL_AI_ON_DEVICE`); off by default.
pub const SETTING: &str = "MELETE_LOCAL_AI_ON_DEVICE";

/// How many days a device keeps library data without reaching the server; none is sent yet.
pub const KEEP_DAYS: i64 = 30;

/// A feature a device may answer, by its key in `GET /api/v1/ai`, and the models it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// `mixes` or `music_search`.
    pub feature: &'static str,
    /// The models it runs, in the order they're loaded.
    pub models: Vec<Model>,
}

/// Whether an admin let devices keep the models.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    Ok(crate::settings::value(pool, SETTING).await?.as_deref() == Some("on"))
}

/// The features devices may answer now, with the models in `folder`: none while it's off;
/// mixes and music by a sentence while the local AI answers them here with `searcher`'s encoder
/// and `mixer`'s head.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn offered(
    pool: &SqlitePool,
    (searcher, mixer): (&Searcher, &Mixer),
    folder: &Path,
) -> sqlx::Result<Vec<Offered>> {
    if !on(pool).await? || !mixer.answers(searcher, pool, folder).await? {
        return Ok(Vec::new());
    }
    let models = vec![searcher.model(), mixer.model()];
    Ok(["mixes", "music_search"]
        .into_iter()
        .map(|feature| Offered {
            feature,
            models: models.clone(),
        })
        .collect())
}

/// Every model of `offered`, each once, in order.
pub fn models(offered: &[Offered]) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for model in offered.iter().flat_map(|o| &o.models) {
        if !models.iter().any(|m| m.id == model.id) {
            models.push(*model);
        }
    }
    models
}

/// The file of `offered`'s models named `name`, if there's one.
pub fn file(offered: &[Offered], name: &str) -> Option<File> {
    models(offered)
        .iter()
        .flat_map(|m| m.files.iter())
        .find(|f| f.name == name)
        .copied()
}

/// What a device kept from `offered` depends on, for `access`, as a short digest that changes
/// whenever any of it does: whether it's on, the features and the models' files by name and
/// SHA-256, and who may see what.
pub fn version(on: bool, offered: &[Offered], access: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(if on { "on\n" } else { "off\n" });
    for o in offered {
        hasher.update(format!("feature {}\n", o.feature));
        for model in &o.models {
            hasher.update(format!("model {}\n", model.id));
        }
    }
    for model in models(offered) {
        for file in model.files {
            hasher.update(format!(
                "file {} {} {}\n",
                file.name, file.bytes, file.sha256
            ));
        }
    }
    hasher.update(format!("access {access}\n"));
    hasher.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `ai_device_changed` event for someone who sees what `access` names: `{"version"}`, which
/// changes whenever what a device may keep does, the models being in `folder`. None while it's
/// off and has been since the stream opened (`shown` remembers), so a device that never kept
/// anything hears nothing.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn event(
    pool: &SqlitePool,
    access: &str,
    folder: &Path,
    shown: &std::sync::atomic::AtomicBool,
) -> sqlx::Result<Option<String>> {
    use std::sync::atomic::Ordering;
    let on = on(pool).await?;
    if on {
        shown.store(true, Ordering::Relaxed);
    }
    if !shown.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let (searcher, mixer) = (Searcher::default(), Mixer::default());
    let offered = offered(pool, (&searcher, &mixer), folder).await?;
    let version = version(on, &offered, access);
    Ok(Some(serde_json::json!({ "version": version }).to_string()))
}

#[cfg(test)]
mod tests;
