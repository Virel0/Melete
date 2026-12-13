//! Music by how it sounds, from the local AI alone (`crate::local_ai::sound`): the description
//! becomes a vector on this server and the tracks whose sound lies nearest answer. Nothing
//! leaves the server, and searches aren't counted against the hourly limit.

use super::*;

/// How many tracks a search by sound gives, nearest first.
const SOUND_RESULTS: usize = 20;

#[derive(Deserialize)]
pub(super) struct SoundSearch {
    /// How the music should sound, in the person's own words.
    query: String,
}

/// The [`SOUND_RESULTS`] tracks the user may see whose sound lies nearest a description, as
/// the music API shows tracks, nearest first.
pub(super) async fn search(
    State(state): State<AiState>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<SoundSearch>,
) -> Result<Json<Value>, ApiError> {
    if !state.sound.answers(&state.pool, &state.models).await? {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "search by sound isn't on; an admin can turn it on under Local AI",
        ));
    }
    let query = described(&body.query)?;
    let ids = state
        .sound
        .nearest(
            &state.pool,
            &state.models,
            &current.access,
            query,
            SOUND_RESULTS,
        )
        .await?;
    let mut found = crate::api::music::track_values(&state.pool, current.user.id, &ids).await?;
    let results: Vec<Value> = ids.iter().filter_map(|id| found.remove(id)).collect();
    Ok(Json(json!({ "results": results })))
}
