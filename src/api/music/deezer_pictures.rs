//! Pictures of music on Deezer that isn't in the library, for music search results: served only
//! on [`crate::deezer::pictures`]' terms, fetched once and kept, at the sizes covers come in.

use super::*;
use crate::deezer::pictures::{self, Picture};

fn no_such_picture() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such picture")
}

pub(super) async fn deezer_picture(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
    Path(name): Path<String>,
    Query(query): Query<CoverQuery>,
) -> Result<Response, ApiError> {
    let size = cover_size(query.size)?;
    let now = crate::db::unix_now();
    let (Some(deezer), Some(picture)) = (&state.deezer, Picture::named(&name)) else {
        return Err(no_such_picture());
    };
    let user = current.user.id;
    if !pictures::servable(&state.pool, &picture, user, now).await? {
        return Err(no_such_picture());
    }
    let dir = picture.folder(&state.covers);
    let sized = size.map(|(width, label)| (width, dir.join(format!("{label}.jpg"))));
    if let Some((_, path)) = &sized
        && let Ok(bytes) = tokio::fs::read(path).await
    {
        return image(bytes);
    }
    let original = dir.join("cover.img");
    let bytes = match tokio::fs::read(&original).await {
        Ok(bytes) => bytes,
        Err(_) => {
            let bytes = fetch(&state.pool, deezer, &picture, user, now).await?;
            keep_remembered(&state, &picture, &original, &bytes).await?;
            bytes
        }
    };
    let Some((width, path)) = sized else {
        return image(bytes);
    };
    let jpeg = resized(&bytes, width).await?;
    keep_remembered(&state, &picture, &path, &jpeg).await?;
    image(jpeg)
}

/// Keeps a picture fetched or made, unless it was forgotten meanwhile: then nothing would
/// remember the file to delete it.
async fn keep_remembered(
    state: &MusicState,
    picture: &Picture,
    path: &std::path::Path,
    bytes: &[u8],
) -> Result<(), ApiError> {
    let _held = crate::picture_listings::KEEPING.lock().await;
    if pictures::remembered(&state.pool, picture).await? {
        keep(&picture.folder(&state.covers), path, bytes).await;
    }
    Ok(())
}

/// The picture from Deezer. When it has none, or fails, that's noted, so it isn't offered or
/// asked for again for a while. Why a fetch failed is logged, never sent.
async fn fetch(
    pool: &SqlitePool,
    deezer: &crate::deezer::Client,
    picture: &Picture,
    user: i64,
    now: i64,
) -> Result<Vec<u8>, ApiError> {
    let why = match deezer.picture(picture).await {
        Ok(Some(bytes)) => return Ok(bytes),
        Ok(None) => no_such_picture(),
        Err(err) => {
            tracing::warn!(error = %err, "couldn't fetch a picture from Deezer");
            ApiError::new(StatusCode::BAD_GATEWAY, "Deezer didn't give the picture")
        }
    };
    pictures::missed(pool, picture, user, now).await?;
    Err(why)
}
