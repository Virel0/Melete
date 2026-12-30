use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const MIB: usize = 1024 * 1024;

struct Delayed {
    width: usize,
    checks: AtomicUsize,
    reread: AtomicUsize,
}

impl MediaSource for Delayed {
    fn size(&self) -> u64 {
        (2 * self.width) as u64
    }

    fn read_at(&self, offset: u64, len: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            assert!(len <= MAX_READ);
            if offset >= self.width as u64 {
                if self.checks.load(Relaxed) == 0 {
                    return Err(ErrorKind::WouldBlock.into());
                }
                self.reread.fetch_add(len, Relaxed);
            }
            Ok(vec![7; len])
        })
    }
}

impl Recovery for Arc<Delayed> {
    fn read(&self, _: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async { None })
    }

    fn recheck(&self, _delay: Duration, _next: Option<usize>) -> BoxFuture<'_, Option<bool>> {
        Box::pin(async move {
            assert_eq!(self.checks.fetch_add(1, Relaxed), 0);
            Some(false)
        })
    }
}

#[tokio::test]
async fn a_large_retry_requires_enough_contiguous_delivery_and_stops_at_eight_mib() {
    for (width, skip, private, allowed) in [
        (4 * MIB, 0, false, true),
        (8 * MIB, 0, false, true),
        (8 * MIB + 1, 0, false, false),
        (2 * MIB, 1, false, false),
        (2 * MIB, 0, true, false),
    ] {
        let primary = Arc::new(Delayed {
            width,
            checks: AtomicUsize::new(0),
            reread: AtomicUsize::new(0),
        });
        let mut layout = super::tests::manifest();
        layout.size = primary.size();
        layout.files[0].size = layout.size;
        layout.private = private;
        layout.piece_len = width as u64;
        layout.hashes = Sha1::digest(vec![7; width]).repeat(2).into();
        let reader = verify(
            primary.clone(),
            Arc::new(layout),
            0,
            None,
            Some(Box::new(primary.clone())),
        )
        .unwrap();
        let mut at = 0;
        while at < width {
            let count = MAX_READ.min(width - at);
            let block = reader.read_at(at as u64, count).await.unwrap();
            assert_eq!(block.len(), count);
            // A one-byte seek breaks continuity, even within the same cached piece.
            at += count;
            if at == MAX_READ {
                at += skip;
            }
        }
        let next = reader.read_at(width as u64, 1).await;
        if allowed {
            assert_eq!(next.unwrap(), [7]);
            assert_eq!(primary.reread.load(Relaxed), width);
        } else {
            assert_eq!(next.unwrap_err().kind(), ErrorKind::WouldBlock);
            assert_eq!(primary.checks.load(Relaxed), 0);
            assert_eq!(primary.reread.load(Relaxed), 0);
        }
    }
}
