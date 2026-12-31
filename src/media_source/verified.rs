//! The grabber can keep a few recent v1 piece tables for active previews.
//! No torrent bytes, file paths or download links go to storage.
use super::{BoxFuture, MAX_READ, MediaSource, Shared};
use sha1::{Digest, Sha1};
use std::{
    collections::VecDeque,
    io::{self, ErrorKind},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

mod metainfo;
mod recovery;
pub(crate) use recovery::{ALTERNATE, Gaps, Missing, Recovered, Recovery};

const LIFETIME: Duration = Duration::from_secs(6 * 3600);

struct Part {
    offset: u64,
    size: u64,
    padding: bool,
    path: Option<[u8; 32]>,
}

pub(crate) struct Manifest {
    pub(crate) private: bool,
    name: [u8; 32],
    size: u64,
    files: Vec<Part>,
    piece_len: u64,
    hashes: Box<[u8]>,
}

type EdgePieces = (usize, std::ops::Range<usize>, std::ops::Range<usize>);

impl Manifest {
    /// Limit the size of any optional Deluge scheduling map.
    pub(crate) fn public_piece_count(&self) -> Option<usize> {
        let count = self.hashes.len() / 20;
        (!self.private && count <= 32768).then_some(count)
    }

    /// A public release with one large file and at most 1 MiB of extras.
    /// Include whole shared pieces around the first and final MiB.
    pub(crate) fn edge_pieces(&self) -> Option<EdgePieces> {
        const MIB: u64 = 1024 * 1024;
        self.public_piece_count()?;
        if self.count() > 16 {
            return None;
        }
        let (index, part) = self
            .files
            .iter()
            .enumerate()
            .max_by_key(|(_, file)| file.size)?;
        if part.padding
            || part.size < 8 * MIB
            || self.size - part.size > MIB
            || !(0..self.count()).all(|i| self.selectable(i))
        {
            return None;
        }
        let span =
            |at: u64| (at / self.piece_len) as usize..(at + MIB).div_ceil(self.piece_len) as usize;
        Some((
            index,
            span(part.offset),
            span(part.offset + part.size - MIB),
        ))
    }

    pub(crate) fn count(&self) -> usize {
        self.files.len()
    }

    // A digest binds Deluge's path to its exact torrent index. Only Deluge can
    // supply an SFTP path, and only after the caller checks the folder mapping.
    pub(crate) fn matches(&self, index: usize, path: &str, size: u64) -> bool {
        let Some(file) = self.files.get(index) else {
            return false;
        };
        let digest = |s: &str| <[u8; 32]>::from(sha2::Sha256::digest(s.as_bytes()));
        file.size == size
            && match file.path {
                None => self.name == digest(path),
                Some(tail) => path.split_once('/').is_some_and(|(root, relative)| {
                    self.name == digest(root) && tail == digest(relative)
                }),
            }
    }

    pub(crate) fn release_sizes(&self) -> (u64, u64) {
        let largest = self
            .files
            .iter()
            .filter(|p| !p.padding)
            .map(|p| p.size)
            .max()
            .unwrap_or(0);
        (largest, self.size)
    }

    /// Compare the complete piece tables of two public, single-file videos.
    /// No part of either file may depend on bytes in another file.
    pub(crate) fn same_video(&self, other: &Self) -> bool {
        !self.private
            && !other.private
            && self.count() == 1
            && other.count() == 1
            && self.selectable(0)
            && other.selectable(0)
            && self.size == other.size
            && self.piece_len == other.piece_len
            && self.hashes == other.hashes
    }

    pub(crate) fn selectable(&self, index: usize) -> bool {
        self.files
            .get(index)
            .is_some_and(|f| !f.padding && f.size > 0)
    }
}

/// Bound to one freshly checked Deluge response. Paths never enter the recent tables.
pub(crate) struct Mapping {
    /// Indexed like paths. Never infer an absent file from an active sibling.
    pub(crate) awaiting: Vec<bool>,
    pub(crate) manifest: Arc<Manifest>,
    pub(crate) root: String,
    pub(crate) paths: Vec<Option<String>>,
}

struct Entry {
    id: i64,
    hash: String,
    manifest: Arc<Manifest>,
    until: Instant,
    used: Instant,
}

#[derive(Default)]
pub(crate) struct Recent(Mutex<VecDeque<Entry>>);

impl Recent {
    pub(crate) fn remember(self: &Arc<Self>, id: i64, hash: &str, bytes: &[u8]) {
        let Some(manifest) = Manifest::parse(bytes, hash) else {
            return;
        };
        let mut entries = self.0.lock().expect("preview manifests");
        let start_timer = entries.is_empty();
        entries.retain(|e| e.id != id && e.until > Instant::now());
        // The one used longest ago makes room. A table something reads with stays, unless
        // they all are being read.
        if entries.len() >= 4 {
            let idle = |e: &Entry| Arc::strong_count(&e.manifest) == 1;
            let oldest = (0..entries.len())
                .min_by_key(|&i| (!idle(&entries[i]), entries[i].used))
                .unwrap_or_default();
            entries.remove(oldest);
        }
        entries.push_back(Entry {
            id,
            hash: hash.to_owned(),
            manifest: Arc::new(manifest),
            until: Instant::now() + LIFETIME,
            used: Instant::now(),
        });
        if start_timer {
            let weak = Arc::downgrade(self);
            tokio::spawn(async move {
                loop {
                    let Some(until) = weak.upgrade().and_then(|recent| {
                        let mut entries = recent.0.lock().expect("preview manifests");
                        entries.retain(|e| e.until > Instant::now());
                        entries.front().map(|e| e.until)
                    }) else {
                        return;
                    };
                    tokio::time::sleep_until(until).await;
                }
            });
        }
    }

    pub(crate) fn get(&self, id: i64, hash: &str) -> Option<Arc<Manifest>> {
        self.0
            .lock()
            .expect("preview manifests")
            .iter_mut()
            .find(|e| e.id == id && e.hash == hash && e.until > Instant::now())
            .map(|e| {
                e.used = Instant::now();
                e.manifest.clone()
            })
    }
}

pub(super) fn verify(
    source: Shared,
    manifest: Arc<Manifest>,
    index: usize,
    neighbors: Option<super::remote::Neighbors>,
    recovery: Option<Box<dyn Recovery>>,
) -> io::Result<Shared> {
    if !manifest.selectable(index) || source.size() != manifest.files[index].size {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Arc::new(Verified {
        source,
        manifest,
        index,
        neighbors,
        recovery,
        last: Default::default(),
    }))
}

struct Verified {
    source: Shared,
    manifest: Arc<Manifest>,
    index: usize,
    neighbors: Option<super::remote::Neighbors>,
    recovery: Option<Box<dyn Recovery>>,
    last: tokio::sync::Mutex<ReadState>,
}

#[derive(Default)]
struct ReadState {
    retry: recovery::Retry,
    piece: Option<(u64, Recovered)>,
    // Only completed reads on this reader count toward a larger retry.
    served: std::ops::Range<u64>,
}

async fn append(
    source: &Shared,
    mut offset: u64,
    mut len: usize,
    bytes: &mut Vec<u8>,
) -> io::Result<()> {
    while len > 0 {
        let count = MAX_READ.min(len);
        match source.read_at(offset, count).await {
            Ok(block) if block.len() == count => bytes.extend_from_slice(&block),
            Err(error) if error.kind() != ErrorKind::UnexpectedEof => return Err(error),
            _ => return Err(ErrorKind::WouldBlock.into()),
        }
        offset += count as u64;
        len -= count;
    }
    Ok(())
}

impl Verified {
    async fn piece(&self, index: u64) -> io::Result<Vec<u8>> {
        let m = &self.manifest;
        let start = index * m.piece_len;
        let end = (start + m.piece_len).min(m.size);
        let mut bytes = Vec::with_capacity((end - start) as usize);
        let first = m.files.partition_point(|f| f.offset + f.size <= start);
        let mut opened = 0;
        for (i, file) in m.files.iter().enumerate().skip(first) {
            if file.offset >= end {
                break;
            }
            if file.size == 0 {
                continue;
            }
            let at = start.max(file.offset);
            let count = (end.min(file.offset + file.size) - at) as usize;
            if file.padding {
                bytes.resize(bytes.len() + count, 0);
            } else if i == self.index {
                append(&self.source, at - file.offset, count, &mut bytes).await?;
            } else {
                // A maliciously fragmented piece must not trigger unbounded SFTP opens.
                opened += 1;
                if opened > 16 {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let neighbors = self.neighbors.as_ref().ok_or(ErrorKind::WouldBlock)?;
                let source = neighbors.open(i, file.size).await?;
                append(&source, at - file.offset, count, &mut bytes).await?;
            }
        }
        let pos = index as usize * 20;
        if Sha1::digest(&bytes)[..] != m.hashes[pos..pos + 20] {
            return Err(ErrorKind::WouldBlock.into());
        }
        // Keep only the verified part of the selected file in the read cache.
        let file = &m.files[self.index];
        let from = file.offset.saturating_sub(start) as usize;
        let to = (end.min(file.offset + file.size) - start) as usize;
        bytes.copy_within(from..to, 0);
        bytes[to - from..].fill(0);
        bytes.truncate(to - from);
        Ok(bytes)
    }
}

impl MediaSource for Verified {
    fn size(&self) -> u64 {
        self.source.size()
    }

    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            if length > MAX_READ {
                return Err(ErrorKind::InvalidInput.into());
            }
            let count = self.size().saturating_sub(offset).min(length as u64) as usize;
            let mut out = Vec::with_capacity(count);
            let mut last = self.last.lock().await;
            // Direct playback opens a fresh reader for every HTTP range.
            // Keep first-block failures immediate even if it spans many pieces.
            let start = if last.piece.is_some() && last.served.end == offset {
                last.served.start
            } else {
                offset
            };
            let served = last.piece.as_ref().map(|_| offset - start);
            while out.len() < count {
                let base = self.manifest.files[self.index].offset;
                let at = base + offset + out.len() as u64;
                let index = at / self.manifest.piece_len;
                if last.piece.as_ref().is_none_or(|(i, _)| *i != index) {
                    let gaps = last.piece.take().and_then(|(prev, data)| {
                        if prev + 1 == index { data.gaps } else { None }
                    });
                    last.piece = Some((
                        index,
                        self.available(
                            index,
                            gaps.as_ref(),
                            base + offset + count as u64,
                            served,
                            &mut last.retry,
                        )
                        .await
                        .inspect_err(|error| self.blocked(index, error))?,
                    ));
                }
                let (cached, data) = last.piece.as_mut().expect("verified piece");
                let bytes = &mut data.bytes;
                let from = (at - base.max(index * self.manifest.piece_len)) as usize;
                let take = (count - out.len()).min(bytes.len() - from);
                out.extend_from_slice(&bytes[from..from + take]);
                // A batch never crosses this request. Retain just its last
                // piece and the scheduling advice for the next read.
                let size = self.manifest.piece_len as usize;
                if bytes.len() > size {
                    *cached += (bytes.len() / size - 1) as u64;
                    *bytes = bytes.split_off(bytes.len() - size);
                }
                if out.len() == count {
                    last.served = start..offset + count as u64;
                }
            }
            Ok(out)
        })
    }
}

/// Reads `data` as a torrent accepted for streaming, for `fuzz`.
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn fed(data: &[u8], hash: &str) {
    if let Some(manifest) = Manifest::parse(data, hash) {
        assert!(manifest.count() > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_unambiguous_bounded_metainfo_and_the_exact_swarm() {
        let good =
            "6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:abcdefghijklmnopqrst";
        let torrent = |info: &str| format!("d8:announce6:secret4:infod{info}ee");
        let bytes = torrent(good);
        let hash = crate::deluge::torrent_hash(bytes.as_bytes()).unwrap();
        assert!(
            Manifest::parse(bytes.as_bytes(), &hash)
                .unwrap()
                .matches(0, "clip.mp4", 7)
        );
        assert!(Manifest::parse(bytes.as_bytes(), &"0".repeat(40)).is_none());
        // Large films often use the largest piece allowed.
        let largest = torrent(&good.replace("16384", "16777216"));
        let largest_hash = crate::deluge::torrent_hash(largest.as_bytes()).unwrap();
        assert!(Manifest::parse(largest.as_bytes(), &largest_hash).is_some());
        for info in [
            format!("4:attr1:l{good}"),
            format!("5:filesle{good}"),
            format!("6:lengthi7e{good}"),
            good.replace("i7e", "i07e"),
            good.replace("i7e", "i16385e"),
            good.replace("16384", "8192"),
            good.replace("16384", "16777217"),
            good.replace("clip.mp4", "dir/.mp4"),
            good.replace("4:name", "12:meta versioni2e4:name"),
            format!("{good}1:z{}{}", "l".repeat(40), "e".repeat(40)),
        ] {
            let data = torrent(&info);
            let hash = crate::deluge::torrent_hash(data.as_bytes()).unwrap_or_default();
            assert!(Manifest::parse(data.as_bytes(), &hash).is_none());
        }
        for n in 0..bytes.len() {
            assert!(Manifest::parse(&bytes.as_bytes()[..n], &hash).is_none());
        }
    }

    #[tokio::test]
    async fn unaligned_reads_verify_both_pieces_and_refetch_after_a_gap() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("source");
        let piece = 2 * MAX_READ;
        let data: Vec<u8> = (0..piece + 5).map(|n| n as u8).collect();
        let mut changed = data.clone();
        changed[piece + 4] ^= 1;
        std::fs::write(&file, &changed).unwrap();
        let manifest = Manifest {
            private: false,
            name: [0; 32],
            files: vec![Part {
                offset: 0,
                size: data.len() as u64,
                padding: false,
                path: None,
            }],
            size: data.len() as u64,
            piece_len: piece as u64,
            hashes: data.chunks(piece).flat_map(Sha1::digest).collect(),
        };
        let source = verify(
            crate::media_source::local(&file).await.unwrap(),
            Arc::new(manifest),
            0,
            None,
            None,
        )
        .unwrap();
        assert_eq!(source.read_at(42, 4).await.unwrap(), data[42..46]);
        assert_eq!(
            source
                .read_at(piece as u64 - 1, 2)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
        std::fs::write(&file, &data).unwrap();
        assert_eq!(
            source.read_at(piece as u64 - 1, 20).await.unwrap(),
            data[piece - 1..]
        );
        assert_eq!(
            source.read_at(0, MAX_READ + 1).await.unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert!(source.read_at(u64::MAX, 1).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn later_grabs_leave_a_piece_table_that_is_being_read() {
        let torrent = b"d4:infod6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:abcdefghijklmnopqrstee";
        let hash = crate::deluge::torrent_hash(torrent).unwrap();
        let recent = Arc::new(Recent::default());
        for id in 1..=4 {
            recent.remember(id, &hash, torrent);
        }
        let watched = recent.get(1, &hash).unwrap();
        for id in 5..=8 {
            recent.remember(id, &hash, torrent);
        }
        assert!(recent.get(1, &hash).is_some());
        let left = |ids: std::ops::RangeInclusive<i64>| {
            ids.filter(|id| recent.0.lock().unwrap().iter().any(|e| e.id == *id))
                .collect::<Vec<_>>()
        };
        assert_eq!(left(1..=8), [1, 6, 7, 8]);

        // Once it's no longer read, the one used longest ago goes, not the one added first.
        drop(watched);
        assert!(recent.get(6, &hash).is_some());
        recent.remember(9, &hash, torrent);
        assert_eq!(left(1..=9), [1, 6, 8, 9]);
    }

    #[test]
    fn edge_windows_include_shared_pieces_and_exclude_private_or_large_packs() {
        let part = |offset, size| Part {
            offset,
            size,
            padding: false,
            path: None,
        };
        let mib = 1024 * 1024;
        let mut manifest = Manifest {
            private: false,
            name: [0; 32],
            size: 9 * mib,
            piece_len: mib,
            files: vec![
                part(0, 140),
                part(140, 8 * mib),
                part(140 + 8 * mib, mib - 140),
            ],
            hashes: vec![0; 9 * 20].into(),
        };
        assert_eq!(manifest.edge_pieces(), Some((1, 0..2, 7..9)));
        manifest.private = true;
        assert!(manifest.edge_pieces().is_none());
        manifest.private = false;
        manifest.files[2].size += 1;
        manifest.size += 1;
        assert!(manifest.edge_pieces().is_none());
    }
}
