//! Consecutive range requests on one ticket. The last piece to arrive in
//! each range looks complete on disk, except for one byte at the very end.
use super::*;
use std::io::{Seek, SeekFrom, Write};
use tokio::time::{Instant as Clock, sleep_until};

mod contention;
mod link;
use link::Profile;

const MIB: usize = 1024 * 1024;

#[tokio::test]
async fn consecutive_ranges_each_recover_then_stop_on_revocation() {
    exercise(2 * MIB, 4, 2, None).await;
}

#[tokio::test]
#[ignore = "paced 100 Mb/s playback over loopback SFTP with a 1 GiB temporary file"]
async fn sustained_watch_through_eight_late_eight_mib_pieces() {
    exercise(8 * MIB, 16, 8, None).await;
}

#[tokio::test]
async fn a_late_large_piece_survives_simulated_retransmissions() {
    exercise(2 * MIB, 4, 1, Some(Profile::Loss)).await;
}

#[tokio::test]
#[ignore = "two paced 1 GiB transfers with simulated SFTP round trips and retransmissions"]
async fn paced_watch_over_a_delayed_link_with_and_without_loss() {
    for profile in [Profile::Delay, Profile::Loss] {
        eprintln!("SFTP profile {profile:?}");
        exercise(8 * MIB, 16, 8, Some(profile)).await;
    }
}

#[tokio::test]
async fn a_backward_seek_verifies_partial_pieces_on_one_ticket() {
    let size = 26 * MIB + 8192;
    let ranges = [size - 4 * MIB..size, 2 * MIB + 17..6 * MIB + 17];
    run(MIB, size, &ranges, 150, Some(Profile::Loss)).await;
}

#[cfg(all(unix, target_pointer_width = "64"))]
#[tokio::test]
#[ignore = "150 Mb/s seeks in a sparse 80 GB file, writes about 2 GiB on a sparse filesystem"]
async fn paced_seeks_across_an_eighty_gb_download() {
    const SIZE: usize = 80_000_000_000;
    const SPAN: usize = 256 * MIB;
    const GIB: usize = 1024 * MIB;
    // Cross 4 GiB, read the last byte, then alternate backward and forward.
    // No two requests share a piece, even at unaligned boundaries.
    let starts = [
        4 * GIB - SPAN / 2,
        SIZE - SPAN,
        17,
        63 * GIB,
        12 * GIB,
        72 * GIB,
        28 * GIB,
        40 * GIB,
    ];
    let ranges = starts.map(|start| start..start + SPAN);
    run(8 * MIB, SIZE, &ranges, 150, Some(Profile::Loss)).await;
}

struct Segment {
    range: std::ops::Range<usize>,
    gap: std::ops::Range<usize>,
    digest: [u8; 32],
}

// Unrequested pieces are sparse zeros. Hash the whole pieces at both
// edges of a seek but include only requested bytes in its expected digest.
fn prepare(
    file: &mut std::fs::File,
    width: usize,
    total: usize,
    ranges: &[std::ops::Range<usize>],
) -> (Vec<u8>, Vec<Segment>) {
    file.set_len(total as u64).unwrap();
    let pieces = total.div_ceil(width);
    let mut torrent = format!(
        "d4:infod6:lengthi{total}e4:name8:clip.mp412:piece lengthi{width}e6:pieces{}:",
        pieces * 20
    )
    .into_bytes();
    let table = torrent.len();
    let zero = sha1::Sha1::digest(vec![0; width]);
    for _ in 0..pieces {
        torrent.extend_from_slice(&zero);
    }
    // Every fixture reads through the final (possibly short) piece.
    assert!(ranges.iter().any(|r| r.end == total));
    let mut segments = Vec::new();
    for range in ranges {
        let first = range.start / width * width;
        let hole = (range.start + range.len() / 2) / width * width;
        assert!(range.start + width <= hole && hole + width <= range.end);
        let mut hash = Sha256::new();
        file.seek(SeekFrom::Start(first as u64)).unwrap();
        for at in (first..range.end).step_by(width) {
            let mut piece = vec![1; width.min(total - at)];
            for (i, block) in piece.chunks_mut(32 * 1024).enumerate() {
                block[..8].copy_from_slice(&((at + i * 32 * 1024) as u64).to_le_bytes());
            }
            let slot = table + at / width * 20;
            torrent[slot..slot + 20].copy_from_slice(&sha1::Sha1::digest(&piece));
            hash.update(&piece[range.start.saturating_sub(at)..piece.len().min(range.end - at)]);
            if at == hole {
                piece[width - 1] = 0;
            }
            file.write_all(&piece).unwrap();
        }
        segments.push(Segment {
            range: range.clone(),
            gap: hole..hole + width,
            digest: hash.finalize().into(),
        });
    }
    torrent.extend_from_slice(b"ee");
    (torrent, segments)
}

async fn exercise(width: usize, count: usize, rounds: usize, profile: Option<Profile>) {
    let span = width * count;
    let ranges: Vec<_> = (0..rounds).map(|i| i * span..(i + 1) * span).collect();
    run(width, rounds * span, &ranges, 100, profile).await;
}

// One uninterrupted media clock for the requested bytes. A forward
// seek earns no read-ahead time. Count the bytes sent in either direction.
struct Playback {
    started: Clock,
    delivered: usize,
    bytes_per_second: f64,
}

impl Playback {
    fn time(&self) -> Duration {
        Duration::from_secs_f64(self.delivered as f64 / self.bytes_per_second)
    }
}

async fn run(
    width: usize,
    size: usize,
    ranges: &[std::ops::Range<usize>],
    mbps: u32,
    profile: Option<Profile>,
) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let staged = dir.path().join("generated");
    let mut file = std::fs::File::create(&staged).unwrap();
    let (torrent, segments) = prepare(&mut file, width, size, ranges);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata().unwrap();
        eprintln!(
            "Fixture: {} bytes, {} allocated",
            metadata.len(),
            metadata.blocks() * 512
        );
    }
    let pool = db::open_in_memory().await;
    let mut server = seedbox::testing::start(dir.path()).await;
    let link = match profile {
        Some(profile) => Some(link::relay(&mut server.port, profile).await),
        None => None,
    };
    let (app, fake, server, _, _) = setup_with(server, &pool).await;
    let admin = login(&pool, "alice", true).await;
    let other = login(&pool, "bob", true).await;
    let hash = publish_torrent(&pool, 7, torrent, false).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    std::fs::rename(staged, place(&root, &fake, &hash, "clip.mp4")).unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(size);
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let mut events = call(&app, &format!("{watch}/health"), &admin, None)
        .await
        .into_body();
    let logins = || server.passwords.lock().unwrap().len();
    let checks = || {
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|v| *v == "core.get_torrents_status")
            .count()
    };
    let mut clock = Playback {
        started: Clock::now(),
        delivered: 0,
        bytes_per_second: f64::from(mbps) * 125_000.,
    };
    for segment in &segments {
        let before = logins();
        let first = segment.range.start;
        let last = segment.range.end - 1;
        let range = format!("bytes={first}-{last}");
        assert_eq!(call(&app, &watch, &other, Some(&range)).await.status(), 404);
        assert_eq!(logins(), before);
        let request = Clock::now();
        let response = call(&app, &watch, &admin, Some(&range)).await;
        // The range handler has already verified the first read at this point.
        let opened = request.elapsed();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            response.headers()[header::CONTENT_RANGE],
            format!("bytes {first}-{last}/{size}")
        );
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            segment.range.len().to_string()
        );
        let initial = checks();
        let elapsed = tokio::time::timeout(
            Duration::from_secs(120),
            segment.consume(response.into_body(), &mut events, &mut file, &mut clock),
        )
        .await
        .expect("range stalled");
        assert_eq!(checks(), initial + 1);
        assert_eq!(logins(), before + 1);
        eprintln!(
            "{first}-{last}: {} MiB verified, opened {opened:?}, elapsed {:?}, peak deficit {:?}",
            clock.delivered / MIB,
            clock.started.elapsed(),
            elapsed
        );
    }
    sqlx::query("DELETE FROM tokens")
        .execute(&pool)
        .await
        .unwrap();
    let before = logins();
    assert_eq!(
        call(&app, &watch, &admin, Some("bytes=0-")).await.status(),
        401
    );
    assert_eq!(logins(), before);
    assert!(fake.lock().unwrap().data_removed.is_empty());
    assert_eq!(
        clock.delivered,
        ranges.iter().map(|r| r.len()).sum::<usize>()
    );
    if let Some(link) = link {
        link.check(clock.delivered);
    }
}

// A slow seek can leave a heartbeat queued on the health stream.
// Only the explicit waiting event permits a repair.
async fn wait_for_gap(events: &mut Body) {
    loop {
        let event = events.frame().await.unwrap().unwrap().into_data().unwrap();
        if event != ":\n\n" {
            assert_eq!(event, "data: waiting\n\n");
            return;
        }
    }
}

impl Segment {
    async fn consume(
        &self,
        mut body: Body,
        events: &mut Body,
        file: &mut std::fs::File,
        clock: &mut Playback,
    ) -> Duration {
        let mut digest = Sha256::new();
        let mut position = self.range.start;
        let mut repaired = false;
        let mut peak = Duration::ZERO;
        while position < self.range.end {
            let mut next = std::pin::pin!(body.frame());
            let frame = tokio::select! {
                frame = &mut next => frame,
                () = wait_for_gap(events), if !repaired => {
                    assert!(position <= self.gap.start);
                    file.seek(SeekFrom::Start((self.gap.end - 1) as u64)).unwrap();
                    file.write_all(&[1]).unwrap();
                    repaired = true;
                    next.await
                }
            };
            let bytes = frame.unwrap().unwrap().into_data().unwrap();
            assert!(!bytes.is_empty());
            // Pace consumption, allowing five seconds of read-ahead. Report
            // deficit against the media clock without gating on host speed.
            peak = peak.max(clock.started.elapsed().saturating_sub(clock.time()));
            position += bytes.len();
            clock.delivered += bytes.len();
            assert!(repaired || position <= self.gap.start);
            digest.update(&bytes);
            sleep_until(clock.started + clock.time().saturating_sub(Duration::from_secs(5))).await;
        }
        assert!(body.frame().await.is_none());
        assert!(repaired);
        assert_eq!(position, self.range.end);
        assert_eq!(<[u8; 32]>::from(digest.finalize()), self.digest);
        peak
    }
}

#[tokio::test]
async fn only_long_watch_ranges_use_smaller_sftp_packets() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let mut data = vec![1; 8 * MIB + 17];
    let torrent = grids::single(&data, "clip.mp4", MIB);
    let hash = publish_torrent(&pool, 7, torrent, false).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let file = place(&root, &fake, &hash, "clip.mp4");
    std::fs::write(&file, &data).unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(data.len());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    // One byte less than 8 MiB keeps the ordinary queue on the same ticket.
    for (start, long) in [(18, false), (17, true)] {
        server.first_read.store(0, Ordering::Relaxed);
        let range = format!("bytes={start}-");
        let response = call(&app, &watch, &admin, Some(&range)).await;
        assert_eq!(response.status(), 206);
        let requested = server.first_read.load(Ordering::Relaxed);
        if long {
            assert_eq!(requested, 128 * 1024);
        } else {
            assert!(requested > 128 * 1024);
        }
        let frame = response
            .into_body()
            .frame()
            .await
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        assert_eq!(
            frame.as_ref(),
            &data[start..start + crate::media_source::MAX_READ]
        );
    }
    // A bad last byte of the first piece still withholds the entire response.
    data[MIB - 1] = 0;
    std::fs::write(file, data).unwrap();
    let waiting = call(&app, &watch, &admin, Some("bytes=17-")).await;
    assert_eq!(waiting.status(), 503);
    assert!(bytes(waiting).await.is_empty());
}
