//! Delay the encrypted SFTP stream before it reaches either endpoint.
//! Model the in-order wait for a TCP retransmission, without dropping
//! bytes from SSH or changing any network settings on the host.
use super::*;
use std::io;
use std::sync::Mutex;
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

// All connections share one serialization budget per direction. Each
// connection still has its own retransmission and delivery order.
#[derive(Clone)]
struct Lane {
    sent: Arc<Mutex<Clock>>,
    mbps: u64,
}

impl Lane {
    fn new(mbps: u64) -> Self {
        Self {
            sent: Arc::new(Mutex::new(Clock::now())),
            mbps,
        }
    }

    fn reserve(&self, now: Clock, bytes: usize) -> Clock {
        let mut sent = self.sent.lock().unwrap();
        *sent = (*sent).max(now) + Duration::from_nanos(bytes as u64 * 8_000 / self.mbps);
        *sent
    }
}

struct Queue {
    lane: Lane,
    available: Clock,
    until_loss: usize,
}

impl Queue {
    fn new(profile: Profile, lane: Lane) -> Self {
        let now = Clock::now();
        Self {
            lane,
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
        let lost = bytes >= self.until_loss;
        if lost {
            self.until_loss += PERIOD;
        }
        self.until_loss -= bytes;
        let sent = self
            .lane
            .reserve(now, bytes + if lost { SEGMENT } else { 0 });
        let delivery = sent + if lost { 3 * ONE_WAY } else { ONE_WAY };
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
    relay_at(port, profile, 250).await
}

/// Model a shared full-duplex link with the given capacity in each direction.
pub(super) async fn relay_at(port: &mut u16, profile: Profile, mbps: u64) -> Link {
    let upstream = Lane::new(mbps);
    let downstream_lane = Lane::new(mbps);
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
            let up = Queue::new(profile, upstream.clone());
            let down = Queue::new(profile, downstream_lane.clone());
            transfers.spawn(async move {
                let mut server = TcpStream::connect(target).await?;
                client.set_nodelay(true)?;
                server.set_nodelay(true)?;
                let (requests, to_client) = client.split();
                let (answers, to_server) = server.split();
                tokio::try_join!(
                    pump(requests, to_server, up, None),
                    pump(answers, to_client, down, Some(counts))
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
    mut queue: Queue,
    counts: Option<Arc<Counts>>,
) -> io::Result<()> {
    let (tx, mut rx) = mpsc::channel(64);
    let read = async move {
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
    let transit = |n: usize| Duration::from_nanos(n as u64 * 32);
    let mut queue = Queue::new(Profile::Loss, Lane::new(250));
    let now = queue.available;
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

#[test]
fn two_connections_share_capacity_but_only_one_waits_for_the_lost_segment() {
    let lane = Lane::new(125);
    let mut a = Queue::new(Profile::Loss, lane.clone());
    let mut b = Queue::new(Profile::Loss, lane);
    let now = Clock::now();
    a.until_loss = SEGMENT;
    let (delayed, lost) = a.schedule(now, SEGMENT);
    assert!(lost);
    let (next, lost) = b.schedule(now, SEGMENT);
    assert!(!lost);
    // The second viewer pays for three segments on the wire, but
    // doesn't have to wait for the first viewer's delivery deadline.
    assert_eq!(
        next,
        now + ONE_WAY + Duration::from_nanos(3 * SEGMENT as u64 * 64)
    );
    assert!(next < delayed);
}
