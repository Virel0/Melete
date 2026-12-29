//! Seekable reads for a mapped file on an authenticated connection.
use super::*;
use crate::seedbox::Connection;
use std::io::{ErrorKind, SeekFrom};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Mutex;

fn read_len(size: u64, offset: u64, length: usize) -> io::Result<usize> {
    if length > MAX_READ {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(size.saturating_sub(offset).min(length as u64) as usize)
}

struct Remote {
    size: u64,
    // An active torrent may list the file before its first write.
    reader: Option<Mutex<Cursor>>,
}

struct Cursor {
    file: russh_sftp::client::fs::File,
    next: Option<u64>,
    // Keep the SSH connection until after the file handle is dropped.
    _connection: Arc<Connection>,
}

/// Open a file mapped into the seedbox's allowed folder by the caller. The first `folder`
/// bytes of `path` are where Deluge saves the download: the server's owner may link that
/// elsewhere, as imports follow it too. Check each component inside the download without
/// following links, then check the open file against Deluge's declared size.
pub(crate) async fn remote(
    connection: Arc<Connection>,
    path: &str,
    folder: usize,
    size: u64,
    mapping: Option<(Arc<verified::Mapping>, usize)>,
    recovery: Option<Box<dyn verified::Recovery>>,
) -> io::Result<Shared> {
    let selected = mapping.as_ref().map(|(set, index)| (set.as_ref(), *index));
    let source = open(connection.clone(), path, folder, size, selected).await?;
    match mapping {
        Some((set, index)) => verified::verify(
            source,
            set.manifest.clone(),
            index,
            Some(Neighbors { set, connection }),
            recovery,
        ),
        None => Ok(source),
    }
}

pub(super) struct Neighbors {
    set: Arc<verified::Mapping>,
    connection: Arc<Connection>,
}

impl Neighbors {
    pub(super) async fn open(&self, index: usize, size: u64) -> io::Result<Shared> {
        let relative = self
            .set
            .paths
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(ErrorKind::WouldBlock)?;
        let path = format!("{}/{}", self.set.root, relative);
        open(
            self.connection.clone(),
            &path,
            self.set.root.len(),
            size,
            Some((&self.set, index)),
        )
        .await
    }
}

async fn open(
    connection: Arc<Connection>,
    path: &str,
    folder: usize,
    size: u64,
    selected: Option<(&verified::Mapping, usize)>,
) -> io::Result<Shared> {
    let parts = path.strip_prefix('/').ok_or(ErrorKind::InvalidInput)?;
    if parts
        .split('/')
        .any(|p| matches!(p, "" | "." | "..") || p.contains(['\\', '\0']))
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    use russh_sftp::{client::error::Error, protocol::StatusCode};

    let growing = selected.is_some();
    let awaiting = selected.is_some_and(|(set, index)| set.awaiting.get(index) == Some(&true));

    let sftp = &connection.sftp;
    let valid = |length: Option<u64>| length.is_some_and(|n| n == size || (growing && n < size));
    for end in path
        .match_indices('/')
        .map(|(at, _)| at)
        .filter(|&at| at > folder)
        .chain([path.len()])
    {
        let attrs = match sftp.symlink_metadata(&path[..end]).await {
            Ok(attrs) => attrs,
            // Keep the ordinary piece verification and backup path. Only another
            // authorized request may look up this name again.
            Err(Error::Status(s)) if awaiting && s.status_code == StatusCode::NoSuchFile => {
                return Ok(Arc::new(Remote { size, reader: None }));
            }
            Err(e) => return Err(e.into()),
        };
        let safe = if end == path.len() {
            attrs.file_type().is_file() && valid(attrs.size)
        } else {
            attrs.file_type().is_dir()
        };
        if !safe {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    let file = sftp.open(path).await?;
    let opened = file.metadata().await?;
    if !opened.file_type().is_file() || !valid(opened.size) {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Arc::new(Remote {
        size,
        reader: Some(Mutex::new(Cursor {
            file,
            next: Some(0),
            _connection: connection,
        })),
    }))
}

impl MediaSource for Remote {
    fn size(&self) -> u64 {
        self.size
    }

    fn prefers_small_first_read(&self) -> bool {
        true
    }

    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            let count = read_len(self.size, offset, length)?;
            if count == 0 {
                return Ok(Vec::new());
            }
            let reader = self.reader.as_ref().ok_or(ErrorKind::WouldBlock)?;
            let mut cursor = reader.lock().await;
            // Keep SFTP's read-ahead for adjacent blocks. Cancellation or a short read leaves
            // the cursor unknown, forcing the next caller to seek from an absolute position.
            if cursor.next.take() != Some(offset) {
                cursor.file.seek(SeekFrom::Start(offset)).await?;
            }
            let mut buf = vec![0; count];
            cursor.file.read_exact(&mut buf).await?;
            cursor.next = Some(offset + count as u64);
            Ok(buf)
        })
    }
}
