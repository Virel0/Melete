//! Seekable media for callers that already selected and authorized the file.
//! Readers report one fixed length and never resolve a path on a seek.

#[cfg(any(test, feature = "pieria"))]
use std::fs::File;
use std::io;
#[cfg(any(test, feature = "pieria"))]
use std::io::ErrorKind;
#[cfg(any(test, feature = "pieria"))]
use std::os::unix::fs::{FileExt, OpenOptionsExt};
#[cfg(any(test, feature = "pieria"))]
use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
mod remote;
pub(crate) mod verified;
pub(crate) use remote::remote;

pub(crate) const MAX_READ: usize = 256 * 1024;
pub(crate) type Shared = Arc<dyn MediaSource>;

pub(crate) trait MediaSource: Send + Sync {
    fn size(&self) -> u64;

    /// Can a smaller first block avoid waiting on network data? Leave this
    /// off for readers that have to verify whole pieces before releasing bytes.
    fn prefers_small_first_read(&self) -> bool {
        false
    }

    /// Return exactly the requested bytes up to EOF, empty at or beyond EOF.
    /// Reject oversized requests before reading or allocating the byte buffer.
    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>>;
}

#[cfg(any(test, feature = "pieria"))]
struct Local {
    file: Arc<File>,
    size: u64,
}

/// Keep the descriptor open even if a temporary file is unlinked or replaced.
/// The length comes from that descriptor and doesn't grow with the file.
#[cfg(any(test, feature = "pieria"))]
pub(crate) async fn local(path: &Path) -> io::Result<Shared> {
    Ok(open_local(path).await?.0)
}

/// Return metadata from the same descriptor as the positional reader.
#[cfg(any(test, feature = "pieria"))]
pub(crate) async fn open_local(path: &Path) -> io::Result<(Shared, std::fs::Metadata)> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok((
            Arc::new(Local {
                file: Arc::new(file),
                size: meta.len(),
            }) as Shared,
            meta,
        ))
    })
    .await?
}

#[cfg(any(test, feature = "pieria"))]
impl MediaSource for Local {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            if length > MAX_READ {
                return Err(ErrorKind::InvalidInput.into());
            }
            let count = self.size.saturating_sub(offset).min(length as u64) as usize;
            if count == 0 {
                return Ok(Vec::new());
            }
            let file = self.file.clone();
            tokio::task::spawn_blocking(move || {
                let mut buf = vec![0; count];
                file.read_exact_at(&mut buf, offset)?;
                Ok(buf)
            })
            .await?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn a_local_reader_keeps_the_open_file_across_path_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("video.mp4");
        std::fs::write(&path, b"abcd").unwrap();
        let file = local(&path).await.unwrap();
        std::fs::rename(&path, dir.path().join("old")).unwrap();
        std::fs::write(&path, b"new").unwrap();
        let (tail, head) = tokio::join!(file.read_at(3, 8), file.read_at(0, 2));
        assert_eq!(tail.unwrap(), b"d");
        assert_eq!(head.unwrap(), b"ab");
        assert!(file.read_at(u64::MAX, MAX_READ).await.unwrap().is_empty());
        assert!(file.read_at(0, usize::MAX).await.is_err());
        assert!(local(dir.path()).await.is_err());
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(local(&link).await.is_err());
    }

    #[tokio::test]
    async fn a_truncated_file_does_not_return_invented_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("video.mp4");
        std::fs::write(&path, b"abcd").unwrap();
        let file = local(&path).await.unwrap();
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(
            file.read_at(0, 4).await.unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }

    #[tokio::test]
    async fn the_original_length_bounds_reads_even_after_growth() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("temporary");
        std::fs::write(&path, b"abc").unwrap();
        let file = local(&path).await.unwrap();
        std::fs::write(&path, b"abcde").unwrap();
        assert_eq!(file.size(), 3);
        assert_eq!(file.read_at(0, MAX_READ).await.unwrap(), b"abc");
        assert!(file.read_at(3, 1).await.unwrap().is_empty());
        assert!(file.read_at(1, 0).await.unwrap().is_empty());
        assert_eq!(
            file.read_at(3, MAX_READ + 1).await.unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }
}
