//! A show's upgrades from its page: its own audio choice saved, then a run for what of it is
//! below its cutoff.

use super::*;
use crate::profiles::audio::RESOLUTIONS;

/// A show's own audio choice, as its page sets it.
#[derive(Deserialize)]
pub(super) struct Choice {
    /// A language code such as "en"; null to keep the profile's.
    audio: Option<String>,
    /// The lowest resolution a release in it may have to replace a file without it; null for
    /// one step below the file's.
    lowest: Option<i64>,
}

/// Saves a wanted series' own audio choice and starts a run for its upgrades: what of it is
/// below its profile's cutoff, and its files known to lack the chosen language.
pub(super) async fn show_upgrades(
    state: State<RunState>,
    current: Extension<CurrentUser>,
    Path(show): Path<i64>,
    Json(choice): Json<Choice>,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    let audio = match choice.audio.as_deref().map(str::trim) {
        None => None,
        Some(code) => match crate::languages::Language::parse(code) {
            Some(language) if language.region.is_none() => Some(language.base),
            _ => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "audio is a language code such as en, or null for the profile's",
                ));
            }
        },
    };
    if choice.lowest.is_some_and(|r| !RESOLUTIONS.contains(&r)) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "lowest is 480, 576, 720, 1080 or 2160, or null for one step below the file's",
        ));
    }
    let lowest = choice.lowest.filter(|_| audio.is_some());
    let mut tx = crate::db::write(&state.pool).await?;
    let changed = sqlx::query(
        "UPDATE wanted_series SET audio_language = ?, lowest_resolution = ? WHERE id = ?",
    )
    .bind(&audio)
    .bind(lowest)
    .bind(show)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    // Only what's imported from now on is checked for the choice.
    sqlx::query(
        "UPDATE downloads SET audio_checked_at = ?
         WHERE wanted_series_id = ? AND state = 'imported' AND audio_checked_at IS NULL",
    )
    .bind(crate::db::unix_now())
    .bind(show)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if changed == 0 {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such wanted series",
        ));
    }
    start_show(state, current, show, Goal::CutoffUnmet).await
}
