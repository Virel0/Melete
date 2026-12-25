//! A complete piece within the selected file. Never request the other
//! files in a pack, even if they cover just one byte at a boundary.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Missing {
    size: u64,
    offset: u64,
    length: usize,
    piece_len: u64,
    expected: [u8; 20],
}

pub(crate) trait Recovery: Send + Sync {
    fn read(&self, piece: Missing) -> BoxFuture<'_, Option<Vec<u8>>>;
}

impl Missing {
    fn whole(m: &Manifest, index: usize, piece: u64) -> Option<Self> {
        let file = m.files.get(index)?;
        let start = piece.checked_mul(m.piece_len)?;
        let end = start.checked_add(m.piece_len)?.min(m.size);
        if m.private || file.padding || start >= end || end > file.offset + file.size {
            return None;
        }
        let at = piece as usize * 20;
        Some(Self {
            size: file.size,
            offset: start.checked_sub(file.offset)?,
            length: (end - start) as usize,
            piece_len: m.piece_len,
            expected: m.hashes[at..at + 20].try_into().ok()?,
        })
    }

    pub(crate) fn matches(&self, manifest: &Manifest, index: usize) -> bool {
        let Some(file) = manifest.files.get(index) else {
            return false;
        };
        let piece = (file.offset + self.offset) / manifest.piece_len;
        Self::whole(manifest, index, piece) == Some(*self)
    }

    // A differently aligned span has no comparable digest until both
    // surrounding donor pieces have been verified. Keep those two full
    // pieces inside this video, even though only part of each is served.
    pub(crate) fn shifted(&self, manifest: &Manifest, index: usize) -> bool {
        let Some(file) = manifest.files.get(index) else {
            return false;
        };
        let len = self.piece_len;
        if manifest.private
            || file.padding
            || file.size != self.size
            || manifest.piece_len != len
            || len > 4 * 1024 * 1024
            || self.length as u64 != len
        {
            return false;
        }
        let skip = (file.offset + self.offset) % len;
        skip != 0
            && self
                .offset
                .checked_sub(skip)
                .is_some_and(|start| start + 2 * len <= file.size)
    }

    pub(crate) async fn read(&self, source: &Shared) -> Option<Vec<u8>> {
        let mut data = Vec::with_capacity(self.length);
        append(source, self.offset, self.length, &mut data)
            .await
            .ok()?;
        // A valid supporting release can contain a different cut.
        // Let another ticket help if these bytes do not reconstruct ours.
        (Sha1::digest(&data)[..] == self.expected).then_some(data)
    }
}

impl Verified {
    pub(super) async fn available(&self, piece: u64) -> io::Result<Vec<u8>> {
        let error = match self.piece(piece).await {
            Ok(data) => return Ok(data),
            Err(e) => e,
        };
        if error.kind() != ErrorKind::WouldBlock {
            return Err(error);
        }
        let Some(recovery) = &self.recovery else {
            return Err(error);
        };
        let Some(missing) = Missing::whole(&self.manifest, self.index, piece) else {
            return Err(error);
        };
        // The primary verifier is the final authority, even if the other
        // reader has already verified its own copy.
        if let Ok(Some(data)) =
            tokio::time::timeout(Duration::from_secs(8), recovery.read(missing)).await
            && data.len() == missing.length
            && Sha1::digest(&data)[..] == missing.expected
        {
            return Ok(data);
        }
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            private: false,
            name: [0; 32],
            files: vec![Part {
                offset: 0,
                size: 7,
                padding: false,
                path: None,
            }],
            size: 7,
            piece_len: 16384,
            hashes: Sha1::digest(b"example").to_vec().into_boxed_slice(),
        }
    }

    #[test]
    fn only_a_complete_aligned_piece_in_a_matching_public_file_can_help() {
        let mut m = manifest();
        let missing = Missing::whole(&m, 0, 0).unwrap();
        assert!(missing.matches(&m, 0));
        m.private = true;
        assert!(!missing.matches(&m, 0));
        assert!(Missing::whole(&m, 0, 0).is_none());
        m.private = false;
        m.hashes[0] ^= 1;
        assert!(!missing.matches(&m, 0));
        let mut m = manifest();
        m.piece_len *= 2;
        assert!(!missing.matches(&m, 0));
        let mut m = manifest();
        m.size += 1;
        assert!(!missing.matches(&m, 0));
        m.files[0].offset = 1;
        assert!(!missing.matches(&m, 0));
        m.files[0].offset = 16384;
        m.size = 16391;
        m.hashes = [&[0u8; 20][..], &m.hashes[..]].concat().into_boxed_slice();
        assert!(missing.matches(&m, 0));
        m.files[0].padding = true;
        assert!(!missing.matches(&m, 0));
    }

    struct Untrusted;
    impl Recovery for Untrusted {
        fn read(&self, _: Missing) -> BoxFuture<'_, Option<Vec<u8>>> {
            Box::pin(async { Some(b"examplX".to_vec()) })
        }
    }

    #[tokio::test]
    async fn verify_the_returned_piece_even_for_a_one_byte_request() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"examplX").unwrap();
        let reader = verify(
            crate::media_source::local(file.path()).await.unwrap(),
            Arc::new(manifest()),
            0,
            None,
            Some(Box::new(Untrusted)),
        )
        .unwrap();
        assert_eq!(
            reader.read_at(0, 1).await.unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        std::fs::write(file.path(), b"example").unwrap();
        assert_eq!(reader.read_at(0, 1).await.unwrap(), b"e");
    }
}
