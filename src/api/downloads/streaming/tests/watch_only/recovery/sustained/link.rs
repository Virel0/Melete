//! Delay the encrypted SFTP stream before it reaches either endpoint.
//! Model the in-order wait for a TCP retransmission, without dropping
//! bytes from SSH or changing any network settings on the host.
use super::*;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const ONE_WAY: Duration = Duration::from_millis(20);
const SEGMENT: usize = 1448;
const PERIOD: usize = 2048 * SEGMENT;
const BLOCK: usize = 32 * 1024;

#[derive(Clone, Copy, Debug)]
pub(super) enum Profile {
    Delay,
    Loss,
}

// Serialization on a 250 Mb/s link. Each direction has its own queue.
fn transit(n: usize) -> Duration {
    Duration::from_nanos(n as u64 * 32)
}

struct Queue {
    sent: Clock,
    available: Clock,
    until_loss: usize,
}

impl Queue {
    fn new(profile: Profile) -> Self {
        let now = Clock::now();
        Self {
            sent: now,
            available: now,
            until_loss: match profile {
                Profile::Delay => usize::MAX,
                Profile::Loss => PERIOD,
            },
        }
    }

    fn schedule(&mut self, now: Clock, bytes: usize) -> (Clock, bool) {
        // A block can cross at most one loss boundary. Later blocks can
        // travel while the lost segment is outstanding but cannot pass it.
        self.sent = self.sent.max(now) + transit(bytes);
        let lost = bytes >= self.until_loss;
        if lost {
            self.until_loss += PERIOD;
            self.sent += transit(SEGMENT);
        }
        self.until_loss -= bytes;
        let delivery = self.sent + if lost { 3 * ONE_WAY } else { ONE_WAY };
        self.available = self.available.max(delivery);
        (self.available, lost)
    }
}

#[derive(Default)]
struct Counts {
    streams: AtomicUsize,
    bytes: AtomicUsize,
    losses: AtomicUsize,
}

pub(super) struct Link {
    profile: Profile,
    counts: Arc<Counts>,
    listener: tokio::task::JoinHandle<()>,
}

impl Link {
    pub(super) fn check(self, size: usize) {
        self.listener.abort();
        let bytes = self.counts.bytes.load(Relaxed);
        let streams = self.counts.streams.load(Relaxed);
        let losses = self.counts.losses.load(Relaxed);
        eprintln!("SFTP downstream {bytes} bytes, {losses} simulated retransmissions");
        assert!(bytes >= size);
        match self.profile {
            Profile::Delay => assert_eq!(losses, 0),
            // Each connection starts its own period and may finish partway through it.
            Profile::Loss => {
                assert!(losses > 0);
                assert!(losses <= bytes / PERIOD && losses + streams > bytes / PERIOD);
            }
        }
    }
}

pub(super) async fn relay(port: &mut u16, profile: Profile) -> Link {
    let target = ("127.0.0.1", *port);
    let socket = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    *port = socket.local_addr().unwrap().port();
    let counts = Arc::new(Counts::default());
    let downstream = counts.clone();
    let listener = tokio::spawn(async move {
        let mut transfers = tokio::task::JoinSet::new();
        while let Ok((mut client, _)) = socket.accept().await {
            let counts = downstream.clone();
            counts.streams.fetch_add(1, Relaxed);
            transfers.spawn(async move {
                let mut server = TcpStream::connect(target).await?;
                client.set_nodelay(true)?;
                server.set_nodelay(true)?;
                let (requests, to_client) = client.split();
                let (answers, to_server) = server.split();
                tokio::try_join!(
                    pump(requests, to_server, profile, None),
                    pump(answers, to_client, profile, Some(counts))
                )
            });
        }
    });
    Link {
        profile,
        counts,
        listener,
    }
}

// Pipeline up to 2 MiB per direction. Sleeping in the read loop would
// charge a full propagation delay for every small buffer.
async fn pump(
    mut source: ReadHalf<'_>,
    mut sink: WriteHalf<'_>,
    profile: Profile,
    counts: Option<Arc<Counts>>,
) -> io::Result<()> {
    let (tx, mut rx) = mpsc::channel(64);
    let read = async move {
        let mut queue = Queue::new(profile);
        loop {
            let mut bytes = vec![0; BLOCK];
            let n = source.read(&mut bytes).await?;
            if n == 0 {
                break;
            }
            bytes.truncate(n);
            let (when, lost) = queue.schedule(Clock::now(), n);
            if tx.send((when, lost, bytes)).await.is_err() {
                break;
            }
        }
        Ok::<_, io::Error>(())
    };
    let write = async move {
        while let Some((when, lost, bytes)) = rx.recv().await {
            if when > Clock::now() {
                sleep_until(when).await;
            }
            sink.write_all(&bytes).await?;
            if let Some(counts) = &counts {
                counts.bytes.fetch_add(bytes.len(), Relaxed);
                counts.losses.fetch_add(usize::from(lost), Relaxed);
            }
        }
        sink.shutdown().await
    };
    tokio::try_join!(read, write)?;
    Ok(())
}

#[test]
fn a_lost_segment_holds_following_data_for_one_round_trip() {
    let mut queue = Queue::new(Profile::Loss);
    let now = queue.sent;
    let start = now + ONE_WAY;
    let (first, lost) = queue.schedule(now, SEGMENT);
    assert!(!lost);
    assert_eq!(first, start + transit(SEGMENT));
    for _ in 1..2047 {
        assert!(!queue.schedule(now, SEGMENT).1);
    }
    let (end, lost) = queue.schedule(now, SEGMENT);
    assert!(lost);
    assert_eq!(end, start + transit(PERIOD + SEGMENT) + 2 * ONE_WAY);
    assert_eq!(queue.schedule(now, SEGMENT), (end, false));
    assert_eq!(
        queue.schedule(end, SEGMENT),
        (end + ONE_WAY + transit(SEGMENT), false)
    );
}
