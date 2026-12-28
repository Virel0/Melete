//! A requester's side: asking for something, looking at a request, withdrawing it, and changing a
//! series' season.

use super::*;
use crate::asked_later::{self, LookedUp};
use crate::deezer::matching;

/// Asks for something. An artist or album found on Deezer is looked up on MusicBrainz first;
/// when that doesn't answer in time, it's kept and looked up in the background
/// ([`asked_later`]), which is answered with 202 and what's kept.
pub(super) async fn create(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Json(new): Json<NewRequest>,
) -> Result<Response, ApiError> {
    let user = &current.user;
    if let Some(why) = requests::refuse_choice(&state.pool, user, &new.kind, &new.choice()).await? {
        return Err(refused(Refused::Invalid(why)));
    }
    let deezer = state.deezer().await?;
    let mb = state.musicbrainz.as_deref();
    let by_deezer = new.deezer_id.map(|id| (id, new.clone()));
    let asked = crate::musicbrainz::for_someone(async {
        // Something found on Deezer is asked for as what it is on MusicBrainz.
        let new = match new.deezer_id {
            Some(_) => {
                let wait = asked_later::AT_ONCE;
                match asked_later::find(&state.pool, deezer, mb, user, new, wait).await? {
                    Ok(new) => new,
                    Err(refused) => return Ok(Err(refused)),
                }
            }
            None => new,
        };
        asked_later::ask(&state.pool, mb, &state.sources, user, new).await
    })
    .await?;
    if let (Ok(_) | Err(Refused::Already(_)), Some((id, new))) = (&asked, &by_deezer) {
        asked_later::asked(&state.pool, user.id, &new.kind, *id).await?;
    }
    let why = match asked {
        Ok(view) => return Ok((StatusCode::CREATED, Json(view)).into_response()),
        Err(why) => why,
    };
    let (Refused::Outside(asked_later::MUSICBRAINZ), Some(deezer), Some((id, new))) =
        (&why, deezer, by_deezer)
    else {
        return Err(refused(why));
    };
    let Some(called) = matching::called(deezer, &new.kind, id).await else {
        return Err(refused(why));
    };
    let now = crate::db::unix_now();
    let kept = asked_later::keep(&state.pool, user.id, &new, called, now)
        .await?
        .map_err(refused)?;
    Ok((StatusCode::ACCEPTED, Json(kept)).into_response())
}

/// What the user asked for that's still being looked up on MusicBrainz, or was given up.
pub(super) async fn looking_up(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Vec<LookedUp>>, ApiError> {
    let mine = asked_later::list(&state.pool, current.user.id).await?;
    Ok(Json(mine))
}

/// Takes one of them back.
pub(super) async fn stop_looking_up(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if asked_later::take_back(&state.pool, id, current.user.id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(refused(Refused::NotFound))
    }
}

pub(super) async fn one(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<RequestView>, ApiError> {
    match requests::get(&state.pool, id).await? {
        Some(view) if view.user_id == current.user.id || current.user.is_admin => Ok(Json(view)),
        _ => Err(refused(Refused::NotFound)),
    }
}

pub(super) async fn withdraw(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    requests::withdraw(&state.pool, id, &current.user)
        .await?
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(refused)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequestChange {
    /// For a series: one season, or null for all of it.
    pub(super) season: Option<i64>,
}

/// Changes what a request still waiting asks for: a series' season.
pub(super) async fn change(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<RequestChange>,
) -> Result<Json<RequestView>, ApiError> {
    requests::change_season(&state.pool, id, &current.user, body.season)
        .await?
        .map(Json)
        .map_err(refused)
}
