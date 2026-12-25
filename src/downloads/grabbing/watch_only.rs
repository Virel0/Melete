//! Prepare one accepted video release for Deluge without creating a download row.
use super::*;
use crate::media_source::verified::Manifest;
use std::sync::Arc;

mod cleanup;
mod public;

pub(crate) struct Stream {
    indexer: Option<i64>,
    search: Option<public::Search>,
    identity: Option<deluge::streaming::Identity>,
    pub(crate) hash: String,
    pub(crate) folder: String,
    pub(crate) title: String,
    pub(crate) manifest: Arc<Manifest>,
}

/// Leave the remote write to the caller after a fresh authorization check.
/// The raw torrent, including any private tracker URLs, ends there.
pub(crate) async fn prepare_stream(
    pool: &SqlitePool,
    p: &Pipeline,
    id: i64,
    cleanup: bool,
) -> anyhow::Result<Result<(Stream, Vec<u8>), Refused>> {
    let Some(seed) = p.seedbox.as_ref().filter(|_| p.deluge.previews) else {
        return Ok(Err(Refused::NoLink));
    };
    let row = match grabbable(pool, id, false).await? {
        Ok(row) if row.wanted_movie_id.is_some() || row.wanted_series_id.is_some() => row,
        Ok(_) => return Ok(Err(Refused::NoRelease)),
        Err(e) => return Ok(Err(e)),
    };
    if row.title.len() > 2048 || row.title.chars().any(char::is_control) {
        return Ok(Err(Refused::NoRelease));
    }
    let Some(link) = row.download_url.as_deref() else {
        return Ok(Err(Refused::NoLink));
    };
    if low_on_room(pool).await? {
        return Ok(Err(Refused::NoRoom));
    }
    let sealing = crate::secrets::sealing(pool).await?;
    let link = crate::secrets::from_store(sealing, crate::secrets::DOWNLOAD_URL, link)?;
    let through = row
        .through_proxy
        .unwrap_or_else(|| crate::proxy::current().setup.at.is_some());
    let (bytes, hash) = match fetch_torrent(&p.fetcher, &link, through).await? {
        Ok((Torrent::File(bytes), hash)) => (bytes, hash),
        Ok(_) => return Ok(Err(Refused::NoLink)),
        Err(e) => return Ok(Err(e)),
    };
    let Some(manifest) = Manifest::parse(&bytes, &hash) else {
        return Ok(Err(Refused::NoLink));
    };
    if let Some(other) = existing(pool, &hash).await? {
        return Ok(Err(Refused::Already(other)));
    }
    if crate::blocklist::blocks(pool, &row.title, Some(&hash)).await? {
        return Ok(Err(Refused::Blocklisted));
    }
    // A reserved name proves nothing about an earlier torrent's owner.
    if p.deluge.destination(&hash).await?.is_some() {
        return Ok(Err(Refused::NotAccepted("already in Deluge".into())));
    }
    let parent = seed.approved_folder();
    let Some(remote) = seed
        .sftp_path(parent)
        .filter(|s| mapped(s) && mapped(parent))
    else {
        return Ok(Err(Refused::NoLink));
    };
    let connection = seed.connect_stream().await?;
    if !connection.own_folder(&remote).await? {
        return Ok(Err(Refused::NoLink));
    }
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
    let folder = format!("{parent}/melete-watch-{:032x}", u128::from_be_bytes(buf));
    if cleanup {
        use russh_sftp::{client::error::Error, protocol::StatusCode};
        let Some(path) = seed.sftp_path(&folder) else {
            return Ok(Err(Refused::NoLink));
        };
        if !matches!(connection.sftp.symlink_metadata(path).await,
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile)
        {
            return Ok(Err(Refused::NoLink));
        }
    }
    let search = if manifest.private {
        None
    } else {
        public::Search::capture(pool, id, &row, &hash).await
    };
    Ok(Ok((
        Stream {
            search,
            hash,
            folder,
            title: row.title,
            indexer: row.indexer_id,
            identity: None,
            manifest: Arc::new(manifest),
        },
        bytes,
    )))
}

fn mapped(path: &str) -> bool {
    path.len() <= 4000
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && !deluge::streaming::reserved(path)
        && path
            .strip_prefix('/')
            .is_some_and(|p| p.split('/').all(|s| !matches!(s, "" | "." | "..")))
}
