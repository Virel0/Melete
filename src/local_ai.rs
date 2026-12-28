//! Melete's own AI, run on the server with no outside service (`docs/LOCAL-AI.md`).
//!
//! The models are the project's, from Helicon, and are only ever loaded from the models folder
//! (`<data>/models`): each file must be the one [`catalogue`] names, by size and SHA-256, or it
//! isn't loaded. An admin places the files there by hand, or, with downloading turned on, has
//! Melete fetch them from Helicon's releases ([`download`]), only when they ask. The code
//! that runs the models is built only with the `local-ai` feature; without it, the files are
//! still checked and listed, and nothing runs.
//!
//! Off by default (`MELETE_LOCAL_AI`). Turned on, the text encoder turns each movie's and
//! series' text into a vector in the background ([`vectors`]), a few at a time, on at most
//! `MELETE_LOCAL_AI_THREADS` cores, and never while a video is transcoded. Search by
//! description ([`search`]), "Featured for you" and titles like one ([`taste`]) answer from
//! those vectors, and mixes from a mood ([`mix`]) from the mix-rules head. Videos with no
//! subtitles can be given some made from their speech ([`subtitles`]), music can be found by
//! how it sounds ([`sound`]), and a subtitle can be translated when someone asks
//! ([`translating`]). With an admin's leave, the apps may keep the models mixes and music by a
//! sentence need on a device ([`on_device`]).

use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

pub mod catalogue;
pub mod download;
pub mod files;
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "the rules are made only by the local AI")
)]
pub mod mix;
pub mod on_device;
pub mod phrase;
pub mod search;
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "tracks are read only by the local AI")
)]
pub mod sound;
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "subtitles are made only by the local AI")
)]
pub mod subtitles;
pub mod taste;
#[cfg(feature = "local-ai")]
pub mod text;
pub mod timings;
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "subtitles are translated only by the local AI")
)]
pub mod translating;
pub mod vectors;

#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;

/// The folder the models are read from, under Melete's data folder.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

/// Starts the local AI's background work, in a build with the `local-ai` feature: titles
/// embedded for local search, subtitles made with `ffmpeg`'s help for videos that have none,
/// audiobooks heard for reading along, tracks read for search by sound, and subtitles translated
/// when someone asks. It does nothing until an admin turns the local AI on.
pub fn start(
    pool: &SqlitePool,
    data_dir: &Path,
    ffmpeg: &Path,
    transcoder: &std::sync::Arc<crate::transcode::Transcoder>,
) {
    #[cfg(feature = "local-ai")]
    {
        tokio::spawn(vectors::run(
            pool.clone(),
            folder(data_dir),
            transcoder.clone(),
        ));
        tokio::spawn(subtitles::model::run(
            pool.clone(),
            folder(data_dir),
            data_dir.join("subtitles"),
            ffmpeg.to_path_buf(),
            transcoder.clone(),
        ));
        tokio::spawn(subtitles::model::run_read_along(
            pool.clone(),
            folder(data_dir),
            ffmpeg.to_path_buf(),
            transcoder.clone(),
        ));
        tokio::spawn(sound::model::run(
            pool.clone(),
            folder(data_dir),
            ffmpeg.to_path_buf(),
            transcoder.clone(),
        ));
        tokio::spawn(translating::model::run(
            pool.clone(),
            folder(data_dir),
            data_dir.join("subtitles"),
            transcoder.clone(),
        ));
    }
    #[cfg(not(feature = "local-ai"))]
    {
        let _ = (pool, data_dir, ffmpeg, transcoder);
        tracing::debug!("this build has no local AI");
    }
}

/// Whether this build can run models: built with the `local-ai` feature.
pub const BUILT: bool = cfg!(feature = "local-ai");

/// Whether an admin turned the local AI on (`MELETE_LOCAL_AI`); off by default.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    Ok(crate::settings::value(pool, "MELETE_LOCAL_AI")
        .await?
        .as_deref()
        == Some("on"))
}

/// How many cores the models may use (`MELETE_LOCAL_AI_THREADS`): by default half the
/// server's, at least one, so a model never takes the whole machine.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn threads(pool: &SqlitePool) -> sqlx::Result<usize> {
    let set = crate::settings::value(pool, "MELETE_LOCAL_AI_THREADS").await?;
    Ok(threads_from(
        set.as_deref(),
        std::thread::available_parallelism().map_or(1, usize::from),
    ))
}

/// The thread count `set` asks for, on a server with `cores`: a whole number from 1 to
/// `cores`, else half of `cores`.
fn threads_from(set: Option<&str>, cores: usize) -> usize {
    let cores = cores.max(1);
    set.and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n >= 1)
        .map_or((cores / 2).max(1), |n| n.min(cores))
}
