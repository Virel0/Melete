//! Open Library's covers, for wanted books: fetched by Open Library's cover id from
//! covers.openlibrary.org, which may hand the image over from the Internet Archive's storage
//! (archive.org), where Open Library keeps its covers. Redirects go only there, over https.
//! Each cover is fetched once and kept in a folder of the server's own; that Open Library has
//! none is believed for [`NONE_FOR`]. Only a JPEG, PNG or WebP of at most [`MAX_COVER`] is kept.

use std::path::{Path, PathBuf};

use super::Client;

/// The largest cover read.
pub const MAX_COVER: usize = 5 * 1024 * 1024;
/// How long Open Library having no cover is believed without asking again, in seconds.
pub const NONE_FOR: u64 = 30 * 24 * 3600;

/// Whether a cover request may follow a redirect to `url`: to the covers server it was sent to
/// (`origin`), or to the Internet Archive's own hosts over https.
pub(super) fn may_follow(url: &reqwest::Url, origin: &reqwest::Url) -> bool {
    if url.origin() == origin.origin() {
        return true;
    }
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https"
        && url.port().is_none()
        && (host == "archive.org" || host.ends_with(".archive.org"))
}

/// Whether `bytes` are a JPEG, PNG or WebP image.
pub fn is_image(bytes: &[u8]) -> bool {
    crate::named_covers::client::is_cover(bytes)
}

/// The content type of an image [`is_image`] took.
pub fn content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

impl Client {
    /// Open Library's cover `id` at its middle size; None when it has none, or what it sends
    /// isn't an image of at most [`MAX_COVER`].
    ///
    /// # Errors
    ///
    /// When Open Library can't be asked, or answers with an error other than "not found".
    pub async fn cover(&self, id: i64) -> anyhow::Result<Option<Vec<u8>>> {
        self.wait_turn().await;
        let mut response = self
            .covers
            .get(format!("{}/b/id/{id}-M.jpg", self.covers_base))
            .query(&[("default", "false")])
            .send()
            .await
            .map_err(|err| anyhow::anyhow!("Open Library's covers: {}", crate::proxy::said(err)))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        anyhow::ensure!(
            response.status().is_success(),
            "Open Library's covers answered {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| anyhow::anyhow!("Open Library's covers: {}", crate::proxy::said(err)))?
        {
            if bytes.len() + chunk.len() > MAX_COVER {
                return Ok(None);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(is_image(&bytes).then_some(bytes))
    }
}

/// The file cover `id` is kept in, and the one saying Open Library has none.
fn files(dir: &Path, id: i64) -> (PathBuf, PathBuf) {
    (
        dir.join(format!("{id}.img")),
        dir.join(format!("{id}.none")),
    )
}

/// Cover `id`: as kept in `dir`, else fetched from Open Library with `client` (None when
/// Open Library is off, so nothing is asked) and kept. None when there's none to give.
///
/// # Errors
///
/// When Open Library can't be asked, or the folder can't be written.
pub async fn cover(
    dir: &Path,
    client: Option<&Client>,
    id: i64,
) -> anyhow::Result<Option<Vec<u8>>> {
    let (file, none) = files(dir, id);
    match tokio::fs::read(&file).await {
        Ok(bytes) => return Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let said_none = tokio::fs::metadata(&none)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age.as_secs() < NONE_FOR);
    let Some(client) = client.filter(|_| !said_none) else {
        return Ok(None);
    };
    let found = client.cover(id).await?;
    tokio::fs::create_dir_all(dir).await?;
    match &found {
        Some(bytes) => {
            // Written whole under another name first, so a cut-off write is never served.
            let part = dir.join(format!(".{id}.part"));
            tokio::fs::write(&part, bytes).await?;
            tokio::fs::rename(&part, &file).await?;
            let _ = tokio::fs::remove_file(&none).await;
        }
        None => tokio::fs::write(&none, b"").await?,
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
