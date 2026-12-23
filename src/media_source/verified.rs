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

const LIFETIME: Duration = Duration::from_secs(6 * 3600);

pub(crate) struct Manifest {
    name: [u8; 32],
    size: u64,
    piece_len: u64,
    hashes: Box<[u8]>,
}

impl Manifest {
    pub(crate) fn matches(&self, name: &str, size: u64) -> bool {
        self.size == size && self.name == <[u8; 32]>::from(sha2::Sha256::digest(name.as_bytes()))
    }
}

struct Entry {
    id: i64,
    hash: String,
    manifest: Arc<Manifest>,
    until: Instant,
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
        if entries.len() >= 4 {
            entries.pop_front();
        }
        entries.push_back(Entry {
            id,
            hash: hash.to_owned(),
            manifest: Arc::new(manifest),
            until: Instant::now() + LIFETIME,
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
            .iter()
            .find(|e| e.id == id && e.hash == hash && e.until > Instant::now())
            .map(|e| e.manifest.clone())
    }
}

pub(super) fn verify(source: Shared, manifest: Arc<Manifest>) -> io::Result<Shared> {
    if source.size() != manifest.size {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Arc::new(Verified {
        source,
        manifest,
        last: Default::default(),
    }))
}

struct Verified {
    source: Shared,
    manifest: Arc<Manifest>,
    last: tokio::sync::Mutex<Option<(u64, Vec<u8>)>>,
}

impl Verified {
    async fn piece(&self, index: u64) -> io::Result<Vec<u8>> {
        let m = &self.manifest;
        let start = index * m.piece_len;
        let len = m.piece_len.min(m.size - start) as usize;
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            let count = MAX_READ.min(len - bytes.len());
            match self.source.read_at(start + bytes.len() as u64, count).await {
                Ok(block) if block.len() == count => bytes.extend_from_slice(&block),
                Err(error) if error.kind() != ErrorKind::UnexpectedEof => return Err(error),
                _ => return Err(ErrorKind::WouldBlock.into()),
            }
        }
        let pos = index as usize * 20;
        if Sha1::digest(&bytes)[..] != m.hashes[pos..pos + 20] {
            return Err(ErrorKind::WouldBlock.into());
        }
        Ok(bytes)
    }
}

impl MediaSource for Verified {
    fn size(&self) -> u64 {
        self.manifest.size
    }

    fn read_at(&self, offset: u64, length: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            if length > MAX_READ {
                return Err(ErrorKind::InvalidInput.into());
            }
            let count = self.size().saturating_sub(offset).min(length as u64) as usize;
            let mut out = Vec::with_capacity(count);
            let mut last = self.last.lock().await;
            while out.len() < count {
                let at = offset + out.len() as u64;
                let index = at / self.manifest.piece_len;
                if last.as_ref().is_none_or(|(i, _)| *i != index) {
                    *last = None;
                    *last = Some((index, self.piece(index).await?));
                }
                let bytes = &last.as_ref().expect("verified piece").1;
                let from = (at % self.manifest.piece_len) as usize;
                let take = (count - out.len()).min(bytes.len() - from);
                out.extend_from_slice(&bytes[from..from + take]);
            }
            Ok(out)
        })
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
                .matches("clip.mp4", 7)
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
            name: [0; 32],
            size: data.len() as u64,
            piece_len: piece as u64,
            hashes: data.chunks(piece).flat_map(Sha1::digest).collect(),
        };
        let source = verify(
            crate::media_source::local(&file).await.unwrap(),
            Arc::new(manifest),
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
}
