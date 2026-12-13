//! Finding music by how it sounds: the sound encoder (the audio half of LAION CLAP) gives each
//! track a vector from a few ten-second stretches of it, in the background ([`making`]), and
//! a description ("a slow, sad piano piece") becomes a vector beside them with the description
//! encoder, the same model's text half ([`search`]). The tracks nearest it answer.
//!
//! Off by default (`MELETE_LOCAL_AI_SOUND_SEARCH`), and only with the local AI on. Nothing
//! leaves the server.

use sqlx::SqlitePool;

pub mod making;
#[cfg(feature = "local-ai")]
pub mod model;
pub mod search;

#[cfg(test)]
mod tests;

/// Whether tracks are read for search by sound, and searched (`MELETE_LOCAL_AI_SOUND_SEARCH`).
pub const SOUND_SETTING: &str = "MELETE_LOCAL_AI_SOUND_SEARCH";

/// Samples a second the sound encoder reads.
pub const RATE: usize = 48_000;

/// Seconds the sound encoder reads at once.
pub const WINDOW: f64 = 10.0;

/// Samples it reads at once.
pub const LONGEST: usize = 10 * RATE;

/// A track at least this long is read at three places, a quarter, half and three quarters of
/// the way in; a shorter one in its middle, and one of a window or less whole.
const THREE_FROM: f64 = 3.0 * WINDOW;

/// Whether search by sound is on: the local AI and its own setting both on.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    Ok(super::on(pool).await?
        && crate::settings::value(pool, SOUND_SETTING)
            .await?
            .as_deref()
            == Some("on"))
}

/// Where in a track of `seconds` (when known) the encoder reads, as the seconds each window
/// starts at: from the start when it's short or its length unknown, else its middle, else three
/// places along it, so the vector is of the music and not its intro.
pub fn windows(seconds: Option<f64>) -> Vec<f64> {
    match seconds.filter(|s| s.is_finite()) {
        Some(s) if s >= THREE_FROM => [0.25, 0.5, 0.75]
            .iter()
            .map(|at| s * at - WINDOW / 2.0)
            .collect(),
        Some(s) if s > WINDOW => vec![(s - WINDOW) / 2.0],
        _ => vec![0.0],
    }
}

/// The mean of `vectors`, scaled to unit length: one vector for a track read at several
/// places. None when there are none, they differ in width, or they cancel out.
pub fn mean(vectors: &[Vec<f32>]) -> Option<Vec<f32>> {
    let width = vectors.first()?.len();
    if width == 0 || vectors.iter().any(|v| v.len() != width) {
        return None;
    }
    let mut sum = vec![0.0_f32; width];
    for vector in vectors {
        for (total, x) in sum.iter_mut().zip(vector) {
            *total += x;
        }
    }
    let length = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > f32::EPSILON).then(|| sum.iter().map(|x| x / length).collect())
}
