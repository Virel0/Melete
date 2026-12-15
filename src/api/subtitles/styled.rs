//! Styled subtitles fetched for a file when an admin asked (`styled_subtitles`), in its subtitle
//! list and behind the stream link's token: listed beside its own tracks, marked `fetched` with
//! where they came from, served as the ASS they're kept as (and as WebVTT), with their fonts
//! listed after the video's own. Only those fitted to the file as it is now are offered.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::super::playback::LoadedFile;
use super::{ApiError, SubtitleState};
use crate::styled_subtitles::{self as styled, Kept};

/// Fetched fonts' ids in a stream's font list start here, after any the video carries.
pub(super) const FIRST_FONT: i64 = 90_000;

/// What's kept for `file` as it is now, with its folder.
pub(super) async fn kept_for(
    state: &SubtitleState,
    file: &LoadedFile,
) -> Result<Option<(Kept, PathBuf)>, ApiError> {
    Ok(styled::current(
        &state.pool,
        &state.cache,
        file.id,
        file.size,
        file.modified_at,
    )
    .await?)
}

/// Fetched styled subtitles as the subtitle list shows them.
pub(super) fn listed(kept: &Kept) -> Value {
    let track = styled::track_id(&kept.language);
    json!({
        "ass_url": format!("subtitles/{track}.ass"),
        "track": track,
        "source": "external",
        "codec": "ass",
        "language": kept.language,
        "title": "Styled, fetched",
        "default": false,
        "forced": false,
        "hearing_impaired": false,
        "text": true,
        "file": null,
        "encoding": "UTF-8",
        "ass": true,
        "fetched": {
            "from": kept.source,
            "release": kept.release,
            "fetched_at": kept.fetched_at,
        },
    })
}

/// The script kept for `file` when `name` is its track id; None otherwise.
pub(super) async fn script(
    state: &SubtitleState,
    file: &LoadedFile,
    name: &str,
) -> Result<Option<PathBuf>, ApiError> {
    Ok(kept_for(state, file)
        .await?
        .filter(|(kept, _)| styled::track_id(&kept.language) == name)
        .map(|(_, folder)| styled::script_path(&folder)))
}

/// The fonts kept with `file`'s fetched subtitles, as a stream's font list shows them.
pub(super) async fn fonts(
    state: &SubtitleState,
    file: &LoadedFile,
    token: &str,
) -> Result<Vec<Value>, ApiError> {
    let Some((kept, _)) = kept_for(state, file).await? else {
        return Ok(Vec::new());
    };
    Ok(kept
        .fonts
        .iter()
        .zip(FIRST_FONT..)
        .map(|(font, id)| {
            json!({
                "id": id,
                "file_name": font.file_name,
                "mime_type": font.mime_type,
                "size": font.size,
                "url": format!("/api/v1/stream/{token}/fonts/{id}"),
            })
        })
        .collect())
}

/// Fetched font `id` of `file`: where it's kept and its type; None when there's no such one.
pub(super) async fn font(
    state: &SubtitleState,
    file: &LoadedFile,
    id: i64,
) -> Result<Option<(PathBuf, String)>, ApiError> {
    let Some(n) = id
        .checked_sub(FIRST_FONT)
        .and_then(|n| usize::try_from(n).ok())
    else {
        return Ok(None);
    };
    let Some((kept, folder)) = kept_for(state, file).await? else {
        return Ok(None);
    };
    Ok(kept
        .fonts
        .get(n)
        .map(|font| (styled::font_path(&folder, n), font.mime_type.clone())))
}
