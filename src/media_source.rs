//! Seekable media for callers that already selected and authorized the file.
//! Readers report one fixed length and never resolve a path on a seek.

use std::io;
use std::sync::Arc;

use futures_util::future::BoxFuture;
mod remote;
pub(crate) use remote::remote;

pub(crate) const MAX_READ: usize = 256 * 1024;
pub(crate) type Shared = Arc<dyn MediaSource>;

pub(crate) trait MediaSource: Send + Sync {
    fn size(&self) -> u64;

    /// Return exactly the requested bytes up to EOF, empty at or beyond EOF.
    /// Reject oversized requests before reading or allocating the byte buffer.
    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>>;
}
