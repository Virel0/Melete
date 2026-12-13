//! Subtitles made on the server by the local AI, from a video's speech or translated from
//! another of its subtitles, in a file's subtitle list and behind the stream link's token:
//! listed beside the others, marked `machine_made`, and served as the WebVTT they're kept as.
//! Only those made for the file as it is now are listed.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::super::playback::LoadedFile;
use super::{ApiError, SubtitleState};
use crate::local_ai::subtitles::{making, track_id};
use crate::local_ai::translating;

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
/// is `external`; `machine_made` tells it from a file beside the video.
pub(super) fn listed(machine: &Machine) -> Value {
    json!({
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
        "ass": false,
        "ass_url": null,
        "machine_made": true,
    })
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
    match tokio::fs::read(&machine.path).await {
        Ok(text) => Ok(Some(text)),
        // Removed since it was listed: the file changed, or went.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}
