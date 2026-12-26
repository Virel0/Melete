//! Repeatable foreground reads with latency and four outages in the
//! supporting copy. Count requests rather than gating on machine speed.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PIECES: usize = 128;
const LEN: usize = 128 * 1024;
const SIZE: usize = PIECES * LEN;
const DELAY: Duration = Duration::from_millis(12);

fn interruption(i: usize) -> bool {
    matches!(i, 29 | 58 | 87 | 116)
}

struct Delayed {
    advice: bool,
    primary: AtomicUsize,
    support: AtomicUsize,
}

impl MediaSource for Delayed {
    fn size(&self) -> u64 {
        SIZE as u64
    }

    fn read_at(&self, offset: u64, len: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            self.primary.fetch_add(1, Relaxed);
            tokio::time::sleep(DELAY).await;
            let i = offset as usize / LEN;
            if interruption(i) {
                Ok(vec![i as u8; len])
            } else {
                Err(ErrorKind::WouldBlock.into())
            }
        })
    }
}

struct Backup(Arc<Delayed>);
impl Recovery for Backup {
    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async move {
            self.0.support.fetch_add(1, Relaxed);
            tokio::time::sleep(DELAY).await;
            let mut bytes = Vec::new();
            for p in pieces {
                let i = p.offset as usize / LEN;
                if interruption(i) {
                    return None;
                }
                bytes.extend(vec![i as u8; LEN]);
            }
            let gaps = self.0.advice.then(|| Gaps {
                at: Instant::now(),
                missing: vec![true; PIECES],
            });
            Some(Recovered { bytes, gaps })
        })
    }
}

async fn measure(advice: bool) -> (usize, usize) {
    let mut layout = super::tests::manifest();
    layout.size = SIZE as u64;
    layout.files[0].size = SIZE as u64;
    layout.piece_len = LEN as u64;
    layout.hashes = (0..PIECES)
        .flat_map(|i| Sha1::digest(vec![i as u8; LEN]))
        .collect();
    let state = Arc::new(Delayed {
        advice,
        primary: AtomicUsize::new(0),
        support: AtomicUsize::new(0),
    });
    let reader = verify(
        state.clone(),
        Arc::new(layout),
        0,
        None,
        Some(Box::new(Backup(state.clone()))),
    )
    .unwrap();
    let start = Instant::now();
    for offset in (0..SIZE).step_by(MAX_READ) {
        let data = reader.read_at(offset as u64, MAX_READ).await.unwrap();
        assert_eq!(data.len(), MAX_READ);
        assert!(
            data.iter()
                .enumerate()
                .all(|(n, &b)| b == ((offset + n) / LEN) as u8)
        );
    }
    let counts = (state.primary.load(Relaxed), state.support.load(Relaxed));
    eprintln!(
        "advice {advice}, primary {}, supporting {}, elapsed {:?}",
        counts.0,
        counts.1,
        start.elapsed()
    );
    counts
}

#[tokio::test]
#[ignore = "timed 16 MiB comparison using delayed in-process readers"]
async fn sustained_recovery_through_four_interruptions() {
    let ordinary = measure(false).await;
    let advised = measure(true).await;
    assert_eq!(ordinary, (PIECES, PIECES - 4));
    assert!(advised.0 < ordinary.0 / 4 && advised.1 < ordinary.1);
}
