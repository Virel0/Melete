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

/// A deadline request must fit within the same budget as a repair.
const RESCUE: Duration = Duration::from_secs(8);

/// How long a finished copy preferred over the primary has for one batch of pieces.
pub(crate) const ALTERNATE: Duration = Duration::from_secs(3);

/// Scheduling advice tied to the previous verified piece of one response.
pub(crate) struct Gaps {
    pub(crate) at: Instant,
    pub(crate) missing: Vec<bool>,
}

impl Gaps {
    fn missing(&self, index: u64) -> bool {
        self.at.elapsed() < Duration::from_secs(30)
            && self.missing.get(index as usize) == Some(&true)
    }
}

/// Candidate bytes still subject to the primary digest check.
pub(crate) struct Recovered {
    pub(crate) bytes: Vec<u8>,
    pub(crate) gaps: Option<Gaps>,
}

pub(crate) trait Recovery: Send + Sync {
    /// A backup passed verification, or the piece is still unavailable.
    fn report(&self, _recovered: bool) {}
    /// A direct read failed even after any permitted retry.
    fn blocked(&self, _pieces: std::ops::Range<usize>) {}
    /// Both sources failed to provide a whole piece for the current read.
    fn prioritize(&self, _piece: Missing) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>>;

    fn alternate<'a>(&'a self, _pieces: &'a [Missing]) -> Option<BoxFuture<'a, Option<Recovered>>> {
        None
    }

    /// Authorize this reread. A true result also marks the next piece
    /// pending, allowing another check only if that read actually fails.
    fn recheck(&self, _delay: Duration, _next: Option<usize>) -> BoxFuture<'_, Option<bool>> {
        Box::pin(async { None })
    }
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

    /// Use the torrent offset, including files before the one being played.
    pub(crate) fn deadline_piece(&self, manifest: &Manifest, index: usize) -> Option<u64> {
        if manifest.piece_len > 8 * 1024 * 1024 || !self.matches(manifest, index) {
            return None;
        }
        Some((manifest.files[index].offset + self.offset) / manifest.piece_len)
    }

    pub(crate) fn matches(&self, manifest: &Manifest, index: usize) -> bool {
        let Some(file) = manifest.files.get(index) else {
            return false;
        };
        let piece = (file.offset + self.offset) / manifest.piece_len;
        Self::whole(manifest, index, piece) == Some(*self)
    }

    // A different piece grid has no comparable digest. The caller must
    // confirm the public search and verify both layers before serving.
    pub(crate) fn shifted(&self, manifest: &Manifest, index: usize) -> bool {
        let Some(file) = manifest.files.get(index) else {
            return false;
        };
        let len = self.piece_len;
        if manifest.private
            || file.padding
            || file.size != self.size
            || len > 4 * 1024 * 1024
            || manifest.piece_len > 4 * 1024 * 1024
        {
            return false;
        }
        if manifest.piece_len != len {
            // Limit the work even when a tiny seek needs several complete
            // donor pieces. No neighbor or padding may enter this span.
            let width = manifest.piece_len;
            let start = file.offset + self.offset;
            let end = start + self.length as u64;
            let first = start / width;
            let after = end.div_ceil(width);
            let count = after - first;
            return count <= 4
                && count * width <= 8 * 1024 * 1024
                && first * width >= file.offset
                && (after * width).min(manifest.size) <= file.offset + file.size;
        }
        if self.length as u64 != len {
            return false;
        }
        let skip = (file.offset + self.offset) % len;
        skip != 0
            && self
                .offset
                .checked_sub(skip)
                .is_some_and(|start| start + 2 * len <= file.size)
    }

    pub(crate) async fn read_all(pieces: &[Self], source: &Shared) -> Option<Vec<u8>> {
        let first = pieces.first()?;
        let length = first.length * pieces.len();
        let mut data = Vec::with_capacity(length);
        append(source, first.offset, length, &mut data).await.ok()?;
        Self::valid(pieces, &data).then_some(data)
    }

    fn valid(pieces: &[Self], data: &[u8]) -> bool {
        let length = pieces[0].length;
        data.len() == pieces.len() * length
            && data
                .chunks_exact(length)
                .zip(pieces)
                .all(|(bytes, piece)| Sha1::digest(bytes)[..] == piece.expected)
    }
}

// Shared by the whole response. A fresh authorization can only continue
// an adjacent run, never replenish its clock, attempt count or byte budget.
#[derive(Default)]
pub(super) struct Retry {
    until: Option<Instant>,
    next: Option<u64>,
    left: u8,
    bytes: u64,
}

impl Retry {
    fn claim(&mut self, piece: u64, length: u64, served: u64) -> Option<(Instant, Duration)> {
        let delay = if let Some(until) = self.until {
            let delay = Duration::from_millis(700);
            if self.next.take() != Some(piece) || served == 0 || Instant::now() + delay >= until {
                return None;
            }
            delay
        } else {
            self.until = Some(Instant::now() + Duration::from_secs(3));
            self.left = 3;
            self.bytes = served.clamp(1024 * 1024, 8 * 1024 * 1024);
            Duration::from_secs(1)
        };
        self.left = self.left.checked_sub(1)?;
        self.bytes = self.bytes.checked_sub(length)?;
        Some((self.until?, delay))
    }
}

impl Verified {
    // A reload that supplies only a fraction of a second can hit the
    // next hole immediately. Include up to three following whole pieces,
    // with no more than one extra MiB, and never cross a file boundary.
    pub(super) fn blocked(&self, piece: u64, error: &io::Error) {
        if error.kind() != ErrorKind::WouldBlock || self.manifest.public_piece_count().is_none() {
            return;
        }
        let Some(recovery) = &self.recovery else {
            return;
        };
        let extra = (1024 * 1024 / self.manifest.piece_len).min(3);
        let count = (piece..=piece + extra)
            .take_while(|&i| Missing::whole(&self.manifest, self.index, i).is_some())
            .count();
        if count > 0 {
            recovery.blocked(piece as usize..piece as usize + count);
        }
    }

    pub(super) async fn available(
        &self,
        piece: u64,
        gaps: Option<&Gaps>,
        end: u64,
        served: Option<u64>,
        retry: &mut Retry,
    ) -> io::Result<Recovered> {
        let deadline = Instant::now() + RESCUE;
        let result = self.read_available(piece, gaps, end).await;
        if let Err(error) = &result
            && error.kind() == ErrorKind::WouldBlock
            && let Some(recovery) = &self.recovery
        {
            // A donor can be tried first based on stale advice. Let the
            // primary prove the gap before spending any remaining time on
            // a deadline request for this exact piece.
            let missing = Missing::whole(&self.manifest, self.index, piece);
            if let Some(missing) = missing
                && Instant::now() < deadline
            {
                let _ = tokio::time::timeout_at(deadline, recovery.prioritize(missing)).await;
            }
            recovery.report(false);
            // No second attempt on a single piece. Recheck the login,
            // torrent and file for every reread on the same handle.
            let m = &self.manifest;
            if let Some(delivered) = served
                && let Some(missing) = missing
                && let Some((until, delay)) = retry.claim(piece, missing.length as u64, delivered)
            {
                let next = (retry.left > 0
                    && m.public_piece_count().is_some()
                    && Missing::whole(m, self.index, piece + 1)
                        .is_some_and(|p| p.length as u64 <= retry.bytes))
                .then_some(piece + 1);
                let attempt = async {
                    let pending = recovery.recheck(delay, next.map(|n| n as usize)).await?;
                    Some((self.piece(piece).await, pending))
                };
                if let Ok(Some((read, pending))) = tokio::time::timeout_at(until, attempt).await {
                    if read.is_ok() && pending {
                        retry.next = next;
                    }
                    return read.map(|bytes| Recovered { bytes, gaps: None });
                }
            }
        }
        result
    }

    async fn read_available(
        &self,
        piece: u64,
        gaps: Option<&Gaps>,
        end: u64,
    ) -> io::Result<Recovered> {
        // Advice only survives a verified recovery and an adjacent read.
        // Fall back to the primary if the supporting ticket has stopped.
        let primary = || async {
            self.piece(piece)
                .await
                .map(|bytes| Recovered { bytes, gaps: None })
        };
        if let Some(data) = self.alternate(piece, end).await {
            return Ok(data);
        }
        if gaps.is_some_and(|g| g.missing(piece)) {
            if let Some(data) = self.rescue(piece, gaps, end).await {
                return Ok(data);
            }
            return primary().await;
        }
        match primary().await {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                self.rescue(piece, None, end).await.ok_or(error)
            }
            other => other,
        }
    }

    // A completed exact copy may serve the rest of a stream, including
    // seeks. Never read ahead of this block or trust the alternate's bytes.
    async fn alternate(&self, piece: u64, end: u64) -> Option<Recovered> {
        let recovery = self.recovery.as_ref()?;
        let m = &self.manifest;
        let first = Missing::whole(m, self.index, piece)?;
        let mut pieces = [first; 4];
        let mut count = 1;
        for i in piece + 1..piece + 4 {
            if i >= end / m.piece_len {
                break;
            }
            let Some(next) = Missing::whole(m, self.index, i) else {
                break;
            };
            if next.length != first.length {
                break;
            }
            pieces[count] = next;
            count += 1;
        }
        let batch = &pieces[..count];
        let read = recovery.alternate(batch)?;
        let data = tokio::time::timeout(ALTERNATE, read).await.ok()??;
        if !Missing::valid(batch, &data.bytes) {
            return None;
        }
        recovery.report(true);
        Some(data)
    }

    async fn rescue(&self, piece: u64, gaps: Option<&Gaps>, end: u64) -> Option<Recovered> {
        let recovery = self.recovery.as_ref()?;
        let m = &self.manifest;
        let mut pieces = vec![Missing::whole(m, self.index, piece)?];
        // Require each additional whole piece to lie inside the current
        // foreground read. Do not prefetch into the next response block.
        if let Some(gaps) = gaps {
            for i in piece + 1..piece + 4 {
                if !gaps.missing(i) || i >= end / m.piece_len {
                    break;
                }
                let Some(extra) = Missing::whole(m, self.index, i) else {
                    break;
                };
                pieces.push(extra);
            }
        }
        // If a later piece is unavailable or corrupt, give the first one
        // its usual chance within the same deadline. Verify every digest
        // here regardless of what the supporting reader already checked.
        tokio::time::timeout(RESCUE, async {
            loop {
                if let Some(data) = recovery.read(pieces.clone()).await
                    && Missing::valid(&pieces, &data.bytes)
                {
                    recovery.report(true);
                    return Some(data);
                }
                if pieces.len() == 1 {
                    return None;
                }
                pieces.truncate(1);
            }
        })
        .await
        .ok()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_claims_share_one_clock_and_the_original_byte_allowance() {
        let mut run = Retry::default();
        let half = 512 * 1024;
        let (until, _) = run.claim(2, half, half).unwrap();
        run.next = Some(3);
        assert_eq!(run.claim(3, half, half * 2).unwrap().0, until);
        run.next = Some(4);
        assert!(run.claim(4, 1, half * 3).is_none());

        for (piece, delivered, late) in [(4, half, false), (3, 0, false), (3, half, true)] {
            let mut run = Retry::default();
            run.claim(2, half, half).unwrap();
            run.next = Some(3);
            if late {
                run.until = Some(Instant::now());
            }
            assert!(run.claim(piece, half, delivered).is_none());
            assert!(run.claim(3, half, half).is_none());
        }
    }

    pub(super) fn manifest() -> Manifest {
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

    #[test]
    fn different_piece_grids_bound_work_and_stay_inside_the_video() {
        const UNIT: u64 = 16384;
        let mut donor = manifest();
        let large = 16 * UNIT;
        donor.size = large;
        donor.files[0].size = large;
        let mut piece = Missing::whole(&manifest(), 0, 0).unwrap();
        piece.size = large;
        piece.length = (4 * UNIT) as usize;
        piece.piece_len = 4 * UNIT;
        assert!(piece.shifted(&donor, 0));
        donor.private = true;
        assert!(!piece.shifted(&donor, 0));
        donor.private = false;
        donor.files[0].offset = 1;
        donor.size += 1;
        assert!(!piece.shifted(&donor, 0));
        piece.offset = UNIT;
        assert!(!piece.shifted(&donor, 0));
        piece.length = (2 * UNIT) as usize;
        piece.piece_len = 2 * UNIT;
        assert!(piece.shifted(&donor, 0));
        piece.offset = large - 2 * UNIT;
        donor.size += UNIT;
        assert!(!piece.shifted(&donor, 0));
        donor.size -= UNIT;
        assert!(piece.shifted(&donor, 0));
        donor.piece_len = 8 * 1024 * 1024;
        assert!(!piece.shifted(&donor, 0));
    }

    struct NoRetry(u64, ErrorKind);

    impl MediaSource for NoRetry {
        fn size(&self) -> u64 {
            2 * self.0
        }

        fn read_at(&self, offset: u64, len: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
            Box::pin(async move {
                if offset < self.0 {
                    Ok(vec![7; len])
                } else {
                    Err(self.1.into())
                }
            })
        }
    }

    impl Recovery for NoRetry {
        fn read(&self, _: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
            Box::pin(async { None })
        }

        fn recheck(&self, _delay: Duration, _next: Option<usize>) -> BoxFuture<'_, Option<bool>> {
            panic!("unexpected retry")
        }
    }

    #[tokio::test]
    async fn never_retry_opening_private_oversized_or_hard_failures() {
        use ErrorKind::{PermissionDenied, WouldBlock};
        for (len, private, opening, error) in [
            (16384, false, true, WouldBlock),
            (16384, true, false, WouldBlock),
            (2 * 1024 * 1024, false, false, WouldBlock),
            (16384, false, false, PermissionDenied),
        ] {
            let mut m = manifest();
            m.private = private;
            m.piece_len = len;
            m.size = 2 * len;
            m.files[0].size = m.size;
            m.hashes = Sha1::digest(vec![7; len as usize]).repeat(2).into();
            let reader = verify(
                Arc::new(NoRetry(len, error)),
                Arc::new(m),
                0,
                None,
                Some(Box::new(NoRetry(len, error))),
            )
            .unwrap();
            if !opening {
                assert_eq!(reader.read_at(0, 1).await.unwrap(), [7]);
            }
            assert_eq!(reader.read_at(len, 1).await.unwrap_err().kind(), error);
        }
    }

    struct Untrusted;
    impl Recovery for Untrusted {
        fn read(&self, _: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
            Box::pin(async {
                Some(Recovered {
                    bytes: b"examplX".to_vec(),
                    gaps: None,
                })
            })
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

    /// A finished copy that goes first, noting what's reported.
    struct First(&'static [u8], Arc<std::sync::Mutex<Vec<bool>>>);
    impl Recovery for First {
        fn report(&self, recovered: bool) {
            self.1.lock().unwrap().push(recovered);
        }

        fn read(&self, _: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
            Box::pin(async { None })
        }

        fn alternate<'a>(&'a self, _: &'a [Missing]) -> Option<BoxFuture<'a, Option<Recovered>>> {
            let bytes = self.0.to_vec();
            Some(Box::pin(async { Some(Recovered { bytes, gaps: None }) }))
        }
    }

    #[tokio::test]
    async fn a_piece_from_the_copy_tried_first_is_reported_once_its_verified() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"example").unwrap();
        for (copy, reported) in [(&b"example"[..], vec![true]), (b"examplX", vec![])] {
            let seen = Arc::default();
            let reader = verify(
                crate::media_source::local(file.path()).await.unwrap(),
                Arc::new(manifest()),
                0,
                None,
                Some(Box::new(First(copy, Arc::clone(&seen)))),
            )
            .unwrap();
            assert_eq!(reader.read_at(0, 1).await.unwrap(), b"e");
            assert_eq!(*seen.lock().unwrap(), reported);
        }
    }
}

#[cfg(test)]
mod paused;

#[cfg(test)]
mod sustained;

#[cfg(test)]
mod large;
