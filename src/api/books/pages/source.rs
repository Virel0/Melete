//! Reading a page's image from its edition's archive or folder, and whether it can be drawn.

use std::path::{Path, PathBuf};

use axum::http::StatusCode;

use super::super::super::ApiError;
use super::{Edition, not_found};
use crate::books::archive::Archive;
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
    let read = crate::library::health::within(&root, crate::library::health::LIMIT, move || {
        if folder {
            read_from_folder(&at, &rel_path, &name)
        } else {
            Archive::open(&at.join(&rel_path)).and_then(|mut a| a.read(&name, MOST_PAGE_BYTES))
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
