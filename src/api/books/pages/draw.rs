//! Drawing a book's images (comic pages, covers, an ebook's pictures) as JPEGs no larger than
//! asked, once each: a drawn image is cached under its edition, the edition file's size and
//! time, and the box it was drawn into.

use std::future::Future;

use axum::http::header;
use axum::response::{IntoResponse, Response};

use super::super::super::ApiError;
use super::cache::{forget_older, note_cached};
use super::source::{read_pdf_page, read_source};
use super::{Edition, Pages, not_found};
use crate::books::shown::drawable;

/// The longest side a JPEG can have (65,535, less a margin ffmpeg's encoder wants).
const JPEG_MOST_SIDE: u32 = 65_500;

/// `file` of `edition` as [`jpeg`] draws it, as a response.
pub(super) async fn drawn(
    state: &Pages,
    edition: &Edition,
    file: &str,
    most: (u32, u32),
    name: impl Future<Output = Result<Option<String>, ApiError>>,
) -> Result<Response, ApiError> {
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        jpeg(state, edition, file, most, name).await?,
    )
        .into_response())
}

/// `file` of `edition` as a JPEG within `most_width` by `most_height` (`u32::MAX` for no
/// limit): from the cache, else drawn from the image `name` gives (asked for only when it isn't
/// cached; None is a 404).
pub(super) async fn jpeg(
    state: &Pages,
    edition: &Edition,
    file: &str,
    (most_width, most_height): (u32, u32),
    name: impl Future<Output = Result<Option<String>, ApiError>>,
) -> Result<Vec<u8>, ApiError> {
    let stamp = format!("{}-{}", edition.size, edition.modified_at);
    let side = |n: u32| {
        if n == u32::MAX {
            "any".to_owned()
        } else {
            n.to_string()
        }
    };
    let stamped = state.cache.join(edition.id.to_string()).join(&stamp);
    let sized = stamped.join(format!("{}x{}", side(most_width), side(most_height)));
    let cached = sized.join(file);
    // Noted when the image can't be drawn at all, so it isn't read again for every request; a
    // PDF's page is drawn to the size asked, so it's noted for that size alone.
    let broken = if edition.format == "pdf" {
        sized.join(format!("{file}.broken"))
    } else {
        stamped.join(format!("{file}.broken"))
    };
    match tokio::fs::read(&cached).await {
        Ok(bytes) => Ok(bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if tokio::fs::try_exists(&broken).await.unwrap_or(false) {
                return Err(not_found());
            }
            // One at a time per core given to drawing: each holds its page in memory.
            let _drawing = state.drawing.acquire().await?;
            let Some(name) = name.await? else {
                return Err(not_found());
            };
            let drawn = if edition.format == "pdf" {
                read_pdf_page(state, edition, &name, (most_width, most_height)).await?
            } else {
                let source = read_source(edition, name).await?;
                drawable(&source).map(|size| (source, size))
            };
            let Some((source, (width, height))) = drawn else {
                forget_older(&state.cache.join(edition.id.to_string()), &stamp).await;
                if let Err(err) = super::super::super::media::save_atomically(&broken, b"").await {
                    tracing::warn!(error = format!("{err:#}"), "could not note a broken image");
                }
                return Err(not_found());
            };
            let (to_width, to_height) = fit(width, height, most_width, most_height);
            let filter = format!("scale={to_width}:{to_height}:flags=lanczos");
            let jpeg =
                match super::super::super::local_artwork::to_jpeg(&state.ffmpeg, &source, &filter)
                    .await
                {
                    Ok(jpeg) => jpeg,
                    Err(err) => {
                        tracing::warn!(error = format!("{err:#}"), "could not draw a book's image");
                        return Err(not_found());
                    }
                };
            forget_older(&state.cache.join(edition.id.to_string()), &stamp).await;
            if let Err(err) = super::super::super::media::save_atomically(&cached, &jpeg).await {
                tracing::warn!(error = format!("{err:#}"), "could not cache a book's image");
            }
            note_cached(state, jpeg.len() as u64);
            Ok(jpeg)
        }
        Err(err) => Err(err.into()),
    }
}

/// The size an image of `width` by `height` is drawn at to fit within `most_width` by
/// `most_height`: never larger than it is nor than a JPEG can be, its shape kept, both sides
/// even (as JPEG's chroma wants).
pub(super) fn fit(width: u32, height: u32, most_width: u32, most_height: u32) -> (u32, u32) {
    let scale = 1f64
        .min(f64::from(most_width.min(JPEG_MOST_SIDE)) / f64::from(width))
        .min(f64::from(most_height.min(JPEG_MOST_SIDE)) / f64::from(height));
    let even = |n: f64| ((n.round() as u32) / 2 * 2).max(2);
    (
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_the_box_without_growing() {
        assert_eq!(fit(1000, 1500, u32::MAX, 1800), (1000, 1500));
        assert_eq!(fit(2000, 3000, u32::MAX, 1800), (1200, 1800));
        assert_eq!(fit(801, 1201, u32::MAX, 600), (400, 600));
        assert_eq!(fit(800, 24_000, 1200, u32::MAX), (800, 24_000));
        assert_eq!(fit(1600, 24_000, 1200, u32::MAX), (1200, 18_000));
        // Never longer than a JPEG can be, its shape kept.
        assert_eq!(fit(1000, 80_000, 1200, u32::MAX), (818, 65_500));
        assert_eq!(fit(80_000, 1000, u32::MAX, 1800), (65_500, 818));
        assert_eq!(fit(100, 1_000_000, u32::MAX, u32::MAX), (6, 65_500));
    }
}
