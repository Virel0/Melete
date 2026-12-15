//! Subtitles made on the server by the local AI, from a video's speech or translated from
//! another of its subtitles, in a file's subtitle list and behind the stream link's token:
//! listed beside the others, marked `machine_made`, and served as the WebVTT they're kept as,
//! or styled as ASS for players that draw it, with the font it's drawn in listed among the
//! file's fonts. Only those made for the file as it is now are listed.

use std::path::PathBuf;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::super::playback::{LoadedFile, load_file};
use super::{ApiError, SubtitleState};
use crate::local_ai::subtitles::styled::{self, font};
use crate::local_ai::subtitles::{making, track_id};
use crate::local_ai::translating;

/// The id the font machine-made subtitles are drawn in has in a file's font list: past any
/// stream index a video has.
pub(super) const FONT_ID: i64 = 80_000;

/// A machine-made subtitle of a file: its id in the list, its language and where it's kept.
pub(super) struct Machine {
    pub track: String,
    pub language: String,
    pub path: PathBuf,
    pub title: &'static str,
}

/// The subtitles made from `file`'s speech or translated for it as it is now, whose file is
/// still there.
pub(super) async fn made_for(
    state: &SubtitleState,
    file: &LoadedFile,
) -> Result<Vec<Machine>, ApiError> {
    let made: Option<(String,)> = sqlx::query_as(
        "SELECT language FROM machine_subtitles
          WHERE file_id = ? AND size = ? AND modified_at = ? AND outcome = 'made'",
    )
    .bind(file.id)
    .bind(file.size)
    .bind(file.modified_at)
    .fetch_optional(&state.pool)
    .await?;
    let mut found = Vec::new();
    if let Some((language,)) = made {
        let path = making::path(&state.cache, file.id, file.size, file.modified_at);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            found.push(Machine {
                track: track_id(&format!("speech:{language}")),
                language,
                path,
                title: "Machine-made",
            });
        }
    }
    let version = (file.id, file.size, file.modified_at);
    for (language, _) in translating::made_for(&state.pool, version).await? {
        let path = translating::path(&state.cache, version, &language);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            found.push(Machine {
                track: track_id(&format!("translated:{language}")),
                language,
                path,
                title: "Machine-translated",
            });
        }
    }
    Ok(found)
}

/// A machine-made subtitle as the subtitle list shows it. Not inside the video, so its source
/// is `external`; `machine_made` tells it from a file beside the video. It's `ass`, with its
/// styled version's URL, when the font has letters for all its text.
pub(super) async fn listed(machine: &Machine) -> Result<Value, ApiError> {
    let drawable = kept(machine)
        .await?
        .is_some_and(|vtt| styled::drawable(&String::from_utf8_lossy(&vtt)));
    let ass_url = drawable.then(|| format!("subtitles/{}.ass", machine.track));
    Ok(json!({
        "track": machine.track,
        "source": "external",
        "codec": "webvtt",
        "language": machine.language,
        "title": machine.title,
        "default": false,
        "forced": false,
        "hearing_impaired": false,
        "text": true,
        "file": null,
        "encoding": null,
        "ass": drawable,
        "ass_url": ass_url,
        "machine_made": true,
    }))
}

/// The WebVTT of `file`'s machine-made subtitle `name`, as kept; None when it has no such one.
pub(super) async fn vtt(
    state: &SubtitleState,
    file: &LoadedFile,
    name: &str,
) -> Result<Option<Vec<u8>>, ApiError> {
    let Some(machine) = made_for(state, file)
        .await?
        .into_iter()
        .find(|m| m.track == name)
    else {
        return Ok(None);
    };
    kept(&machine).await
}

/// The WebVTT `machine` is kept as; None when it's gone.
async fn kept(machine: &Machine) -> Result<Option<Vec<u8>>, ApiError> {
    match tokio::fs::read(&machine.path).await {
        Ok(text) => Ok(Some(text)),
        // Removed since it was listed: the file changed, or went.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// `file_id`'s machine-made subtitle `name` as styled ASS, made from the WebVTT kept for it and
/// laid out for the video's size; 404 when it has no such subtitle, or when the font has no
/// letters for its text (the WebVTT is for that).
pub(super) async fn ass(
    state: &SubtitleState,
    file_id: i64,
    name: &str,
) -> Result<Response, ApiError> {
    let file = load_file(&state.pool, &state.ffprobe, file_id).await?;
    let no_track = || ApiError::new(StatusCode::NOT_FOUND, "no such subtitle track");
    let machine = made_for(state, &file)
        .await?
        .into_iter()
        .find(|m| m.track == name)
        .ok_or_else(no_track)?;
    let vtt = kept(&machine).await?.ok_or_else(no_track)?;
    let video = file
        .media
        .as_ref()
        .and_then(|m| m.video.first())
        .and_then(|v| Some((v.width?, v.height?)));
    let script =
        styled::styled(&String::from_utf8_lossy(&vtt), machine.title, video).ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "these subtitles have letters the subtitle font doesn't; use their WebVTT",
            )
        })?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/x-ass; charset=UTF-8"),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        script,
    )
        .into_response())
}

/// The font machine-made subtitles are drawn in, as the file's font list shows it, when
/// `file` has one; reached under the stream link `token`.
pub(super) async fn listed_font(
    state: &SubtitleState,
    file: &LoadedFile,
    token: &str,
) -> Result<Option<Value>, ApiError> {
    if made_for(state, file).await?.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!({
        "id": FONT_ID,
        "file_name": font::FILE_NAME,
        "mime_type": "font/ttf",
        "size": font::FONT.len(),
        "url": format!("/api/v1/stream/{token}/fonts/{FONT_ID}"),
    })))
}

/// The font machine-made subtitles are drawn in, for a file that has one; 404 otherwise.
pub(super) async fn font(state: &SubtitleState, file: &LoadedFile) -> Result<Response, ApiError> {
    if made_for(state, file).await?.is_empty() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such font"));
    }
    Ok((
        [
            (header::CONTENT_TYPE, "font/ttf"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        font::FONT,
    )
        .into_response())
}

#[cfg(test)]
mod tests;
