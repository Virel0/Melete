//! Reading a page's image from its edition's archive or folder, and whether it can be drawn.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::StatusCode;

use super::super::super::ApiError;
use super::{Edition, Pages, not_found};
use crate::books::unpacked;
use crate::library::books::{MOST_PAGE_BYTES, MOST_PIXELS};

/// An image's size, when its header gives one and it isn't too large to draw.
pub(super) fn drawable(image: &[u8]) -> Option<(u32, u32)> {
    let size = imagesize::blob_size(image).ok()?;
    let (width, height) = (
        u32::try_from(size.width).ok()?,
        u32::try_from(size.height).ok()?,
    );
    (width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MOST_PIXELS)
        .then_some((width, height))
}

/// The image `name` from the edition's archive or folder, read with the caps a scan reads with;
/// a 503 while the library isn't responding, a 404 when it's gone or can't be read.
pub(super) async fn read_source(edition: &Edition, name: String) -> Result<Vec<u8>, ApiError> {
    let root = PathBuf::from(&edition.root);
    let (at, rel_path, folder) = (
        root.clone(),
        edition.rel_path.clone(),
        edition.format == "images",
    );
    let limit = match edition.format.as_str() {
        // Read whole the first time, to be unpacked.
        "cbr" | "cb7" => whole_file_limit(edition.size),
        _ => crate::library::health::LIMIT,
    };
    let read = crate::library::health::within(&root, limit, move || {
        if folder {
            read_from_folder(&at, &rel_path, &name)
        } else {
            unpacked::open_to_read(&at.join(&rel_path))
                .and_then(|mut a| a.read(&name, MOST_PAGE_BYTES))
        }
    })
    .await;
    match read {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(err)) => {
            tracing::warn!(error = format!("{err:#}"), "could not read a comic page");
            Err(not_found())
        }
        Err(_) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "the library isn't responding",
        )),
    }
}

/// A page from a folder of images: a file in the folder itself (a link out of the library isn't
/// followed), no larger than a page is read with.
fn read_from_folder(root: &Path, rel_path: &str, name: &str) -> anyhow::Result<Vec<u8>> {
    let root = std::fs::canonicalize(root)?;
    let folder = std::fs::canonicalize(root.join(rel_path))?;
    let path = std::fs::canonicalize(folder.join(name))?;
    anyhow::ensure!(
        path.starts_with(&root) && path.parent() == Some(folder.as_path()),
        "the page isn't in its folder"
    );
    let metadata = std::fs::metadata(&path)?;
    anyhow::ensure!(
        metadata.is_file() && metadata.len() <= MOST_PAGE_BYTES,
        "the page isn't a file small enough to read"
    );
    Ok(std::fs::read(&path)?)
}

/// How long reading a file of `size` bytes whole from its library may take: the library's usual
/// limit and a second more for each MiB, as a network share can be slow.
fn whole_file_limit(size: i64) -> Duration {
    let size = u64::try_from(size)
        .unwrap_or(0)
        .min(crate::books::pdf::MOST_BYTES);
    crate::library::health::LIMIT + Duration::from_secs(size >> 20)
}

/// Page `name` (its place, `0` for the first) of a PDF drawn to fit `most`, as a PPM image
/// with its size; None when the PDF, or the page at this size, can't be read or drawn (the
/// same each time: an encrypted PDF among them). The PDF is read here, through the library's
/// time limit, so drawing's own clock counts only the drawing; a 503 while the library isn't
/// responding, or when drawing failed this once (its time or memory ran out).
pub(super) async fn read_pdf_page(
    state: &Pages,
    edition: &Edition,
    name: &str,
    most: (u32, u32),
) -> Result<Option<(Vec<u8>, (u32, u32))>, ApiError> {
    let (Some(renderer), Ok(index)) = (state.renderer.clone(), name.parse::<usize>()) else {
        return Err(not_found());
    };
    let root = PathBuf::from(&edition.root);
    let path = root.join(&edition.rel_path);
    let read = crate::library::health::within(&root, whole_file_limit(edition.size), move || {
        crate::books::pdf::read(&path)
    })
    .await;
    let pdf = match read {
        Ok(Ok(pdf)) if crate::books::pdf::encrypted(&pdf) => return Ok(None),
        Ok(Ok(pdf)) => pdf,
        Ok(Err(err)) if crate::books::pdf::unreadable(&err) => return Ok(None),
        Ok(Err(err)) => {
            tracing::warn!(error = format!("{err:#}"), "could not read a PDF");
            return Err(not_found());
        }
        Err(_) => {
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "the library isn't responding",
            ));
        }
    };
    let drawn =
        tokio::task::spawn_blocking(move || crate::books::pdf::page(&renderer, pdf, index, most))
            .await?;
    let again = || {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "the page couldn't be drawn just now",
        )
    };
    match drawn {
        Ok(ppm) => match ppm_size(&ppm) {
            Some(size) => Ok(Some((ppm, size))),
            None => {
                tracing::warn!("the PDF reader's page isn't a PPM image");
                Err(again())
            }
        },
        Err(err) if crate::books::pdf::unreadable(&err) => {
            tracing::warn!(error = format!("{err:#}"), "a PDF's page can't be drawn");
            Ok(None)
        }
        Err(err) => {
            tracing::warn!(error = format!("{err:#}"), "could not draw a PDF's page");
            Err(again())
        }
    }
}

/// The size a PPM image's header (`P6`, width, height, 255, each on its line) gives.
fn ppm_size(ppm: &[u8]) -> Option<(u32, u32)> {
    let mut lines = ppm.splitn(4, |b| *b == b'\n');
    (lines.next()? == b"P6").then_some(())?;
    let size = std::str::from_utf8(lines.next()?).ok()?;
    let (width, height) = size.split_once(' ')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}
