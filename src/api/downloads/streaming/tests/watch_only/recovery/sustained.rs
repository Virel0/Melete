//! Consecutive range requests on one ticket. The last piece to arrive in
//! each range looks complete on disk, except for one byte at the very end.
use super::*;
use std::io::{Seek, SeekFrom, Write};
use tokio::time::{Instant as Clock, sleep_until};

mod link;
use link::Profile;

const MIB: usize = 1024 * 1024;
const RATE: f64 = 100_000_000. / 8.;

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

struct Segment {
    range: std::ops::Range<usize>,
    gap: std::ops::Range<usize>,
    digest: [u8; 32],
}

// Generate one piece at a time. Give each packet a different position
// marker so that repeating a buffer after a retry fails the comparison.
fn prepare(
    file: &mut std::fs::File,
    width: usize,
    count: usize,
    rounds: usize,
) -> (Vec<u8>, Vec<Segment>) {
    let total = rounds * count * width;
    let mut torrent = format!(
        "d4:infod6:lengthi{total}e4:name8:clip.mp412:piece lengthi{width}e6:pieces{}:",
        rounds * count * 20
    )
    .into_bytes();
    let mut segments = Vec::new();
    for round in 0..rounds {
        let start = round * count * width;
        let hole = start + count / 2 * width;
        let mut hash = Sha256::new();
        for at in (start..start + count * width).step_by(width) {
            let mut piece = vec![1; width];
            for (i, block) in piece.chunks_mut(32 * 1024).enumerate() {
                block[..8].copy_from_slice(&((at + i * 32 * 1024) as u64).to_le_bytes());
            }
            torrent.extend_from_slice(&sha1::Sha1::digest(&piece));
            hash.update(&piece);
            if at == hole {
                piece[width - 1] = 0;
            }
            file.write_all(&piece).unwrap();
        }
        segments.push(Segment {
            range: start..start + count * width,
            gap: hole..hole + width,
            digest: hash.finalize().into(),
        });
    }
    torrent.extend_from_slice(b"ee");
    (torrent, segments)
}

async fn exercise(width: usize, count: usize, rounds: usize, profile: Option<Profile>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let staged = dir.path().join("generated");
    let mut file = std::fs::File::create(&staged).unwrap();
    let (torrent, segments) = prepare(&mut file, width, count, rounds);
    let size = rounds * width * count;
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
    let started = Clock::now();
    for segment in &segments {
        let before = logins();
        let first = segment.range.start;
        let last = segment.range.end - 1;
        let range = format!("bytes={first}-{last}");
        assert_eq!(call(&app, &watch, &other, Some(&range)).await.status(), 404);
        assert_eq!(logins(), before);
        let response = call(&app, &watch, &admin, Some(&range)).await;
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            response.headers()[header::CONTENT_RANGE],
            format!("bytes {first}-{last}/{size}")
        );
        let initial = checks();
        let elapsed = segment
            .consume(response.into_body(), &mut events, &mut file, started)
            .await;
        assert_eq!(checks(), initial + 1);
        assert_eq!(logins(), before + 1);
        eprintln!(
            "{} MiB verified, elapsed {:?}, peak deficit {:?}",
            segment.range.end / MIB,
            started.elapsed(),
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
    if let Some(link) = link {
        link.check(size);
    }
}

impl Segment {
    async fn consume(
        &self,
        mut body: Body,
        events: &mut Body,
        file: &mut std::fs::File,
        started: Clock,
    ) -> Duration {
        let mut digest = Sha256::new();
        let mut position = self.range.start;
        let mut repaired = false;
        let mut peak = Duration::ZERO;
        let media_time = |n: usize| Duration::from_secs_f64(n as f64 / RATE);
        while position < self.range.end {
            let mut next = std::pin::pin!(body.frame());
            let frame = tokio::select! {
                frame = &mut next => frame,
                event = events.frame(), if !repaired => {
                    assert_eq!(event.unwrap().unwrap().into_data().unwrap(), "data: waiting\n\n");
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
            peak = peak.max(started.elapsed().saturating_sub(media_time(position)));
            position += bytes.len();
            assert!(repaired || position <= self.gap.start);
            digest.update(&bytes);
            sleep_until(started + media_time(position).saturating_sub(Duration::from_secs(5)))
                .await;
        }
        assert!(body.frame().await.is_none());
        assert!(repaired);
        assert_eq!(position, self.range.end);
        assert_eq!(<[u8; 32]>::from(digest.finalize()), self.digest);
        peak
    }
}
