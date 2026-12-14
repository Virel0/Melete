//! Asking for one of a file's text subtitles translated into another language by the local
//! AI, for anyone who may play the file, once an admin has turned translation on. The
//! translation is made in the background and then listed with the file's subtitles as
//! machine-made; asking again says where it stands.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::auth::CurrentUser;
use super::super::playback::{load_file, require_playable};
use super::{ApiError, SubtitleState, tracks_of, webvtt_of};
use crate::languages::Language;
use crate::local_ai::subtitles::track_id;
use crate::local_ai::translating::{self, Ask, Standing};

/// What's asked for: a track from the subtitle list and the language to translate it into.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wanted {
    track: String,
    language: String,
}

fn unprocessable(why: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, why)
}

/// Asks for track `track` of file `id` in `language`: kept for the background task, unless a
/// translation into it was made for the file as it is or is waiting.
pub(super) async fn translate(
    State(state): State<SubtitleState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(wanted): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    require_playable(&state.pool, &current.access, id).await?;
    if !crate::local_ai::BUILT || !translating::on(&state.pool).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "translating subtitles is off; an admin turns it on under Features, Local AI",
        ));
    }
    let into = Language::parse(&wanted.language)
        .ok_or_else(|| unprocessable("language isn't a language code, like en or fra"))?
        .base;
    let tracks = tracks_of(&state, id).await?;
    let track = tracks
        .iter()
        .find(|t| t["track"] == wanted.track.as_str())
        .ok_or_else(|| unprocessable("the file has no such subtitle track"))?;
    if track["text"] != true {
        return Err(unprocessable("picture subtitles have no text to translate"));
    }
    let from = track["language"]
        .as_str()
        .and_then(Language::parse)
        .ok_or_else(|| unprocessable("the subtitle's language isn't known"))?
        .base;
    if from == into {
        return Err(unprocessable("the subtitle is in that language already"));
    }
    if translating::translator(&from, &into).is_none() {
        let can = translating::into_from(&from);
        return Err(unprocessable(match can.is_empty() {
            true => format!("no model here translates from {from}"),
            false => format!(
                "no model here translates {from} into {into}, only into {}",
                can.join(", ")
            ),
        }));
    }
    let file = load_file(&state.pool, &state.ffprobe, id).await?;
    let vtt = webvtt_of(&state, &file, &wanted.track).await?;
    let vtt = String::from_utf8_lossy(&vtt);
    let ask = Ask {
        version: (file.id, file.size, file.modified_at),
        track: &wanted.track,
        from: &from,
        into: &into,
        vtt: &vtt,
    };
    let standing = translating::ask(&state.pool, &state.cache, &ask).await?;
    let (state, error) = match standing {
        Standing::Waiting => {
            crate::jobs::MACHINE_TRANSLATIONS.notify_one();
            ("waiting", None)
        }
        Standing::Made => ("made", None),
        Standing::Failed(why) => {
            crate::jobs::MACHINE_TRANSLATIONS.notify_one();
            ("failed", Some(why))
        }
    };
    Ok(Json(json!({
        "track": track_id(&format!("translated:{into}")),
        "language": into,
        "state": state,
        "error": error,
    })))
}
