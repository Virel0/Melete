//! Concurrent watch requests through the same constrained SFTP link. Each
//! viewer has a separate ticket, piece repair, digest and playback clock.
use super::*;
use crate::media_source::MAX_READ;
use std::io::Read;

#[tokio::test]
async fn simultaneous_watch_streams_share_one_link() {
    // Always exercise the contended case. The extended comparison writes
    // about 1 GiB in all and uses real time for both 100 Mb/s consumers.
    if std::env::var_os("MELETE_TEST_WATCH_CONTENTION").is_some() {
        for capacity in [250, 125] {
            exercise_pair(capacity, 8 * MIB, 256 * MIB).await;
        }
    } else {
        exercise_pair(125, 2 * MIB, 8 * MIB).await;
    }
}

struct Viewer {
    token: String,
    watch: String,
    events: Body,
    file: std::fs::File,
    segment: Segment,
}

impl Viewer {
    async fn open(&self, app: &Router, length: usize) -> Body {
        let start = self.segment.range.start;
        let end = start + length - 1;
        let size = self.segment.range.end;
        let range = format!("bytes={start}-{end}");
        let response = call(app, &self.watch, &self.token, Some(&range)).await;
        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers()[header::CONTENT_RANGE],
            format!("bytes {start}-{end}/{size}")
        );
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            length.to_string()
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
        response.into_body()
    }

    async fn play(&mut self, body: Body, started: Clock) -> (Duration, Duration) {
        let mut clock = Playback {
            started,
            delivered: 0,
            bytes_per_second: 12_500_000.,
        };
        let peak = self
            .segment
            .consume(body, &mut self.events, &mut self.file, &mut clock)
            .await;
        assert_eq!(clock.delivered, self.segment.range.len());
        (started.elapsed(), peak)
    }
}

async fn exercise_pair(capacity: u64, width: usize, span: usize) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let mut server = seedbox::testing::start(dir.path()).await;
    let link = link::relay_at(&mut server.port, Profile::Loss, capacity).await;
    let (app, fake, server, _, _) = setup_with(server, &pool).await;

    let start = async |id: i64, name: &str, offset: usize| {
        let token = login(&pool, name, true).await;
        let staged = dir.path().join(id.to_string());
        let mut file = std::fs::File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&staged)
            .unwrap();
        let size = offset + span;
        let range = offset..size;
        let (torrent, mut segments) = prepare(&mut file, width, size, std::slice::from_ref(&range));
        let hash = publish_torrent(&pool, id, torrent, false).await;
        let url = format!("/api/v1/releases/{id}/stream");
        let ticket = json_response(request(&app, "POST", &url, &token).await).await;
        let list = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
        std::fs::rename(staged, place(&root, &fake, &hash, "clip.mp4")).unwrap();
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(size);
        let files = json_response(call(&app, &list, &token, None).await).await;
        let watch = format!(
            "/api/v1/watch/{}",
            files["items"][0]["id"].as_str().unwrap()
        );
        let events = call(&app, &format!("{watch}/health"), &token, None).await;
        assert_eq!(events.status(), 200);
        Viewer {
            token,
            watch,
            events: events.into_body(),
            file,
            segment: segments.pop().unwrap(),
        }
    };
    // Same display name but different offsets in the generated media.
    let mut a = start(7, "alice", 0).await;
    let mut b = start(8, "bob", width).await;
    assert_ne!(a.segment.digest, b.segment.digest);
    let logins = || server.passwords.lock().unwrap().len();
    let before = logins();
    for (owner, other) in [(&a, &b), (&b, &a)] {
        assert_eq!(
            call(&app, &owner.watch, &other.token, Some("bytes=0-9"))
                .await
                .status(),
            404
        );
    }
    assert_eq!(logins(), before);
    let started = Clock::now();
    let (left, right) = tokio::time::timeout(Duration::from_secs(120), async {
        // Hold both bodies open before consuming either one.
        let (left, right) = tokio::join!(a.open(&app, span), b.open(&app, span));
        tokio::join!(a.play(left, started), b.play(right, started))
    })
    .await
    .expect("shared transfers stalled");
    assert_eq!(logins(), before + 2);
    // At least the payload itself must pass through one shared budget.
    let floor = Duration::from_secs_f64((2 * span) as f64 / (capacity * 125_000) as f64);
    assert!(left.0.max(right.0) >= floor);
    eprintln!(
        "{capacity} Mb/s shared, {} MiB each, elapsed and peak deficit {left:?} {right:?}",
        span / MIB
    );
    revoke_during_replay(&app, &pool, &a, &mut b).await;
    assert_eq!(logins(), before + 4);
    assert!(fake.lock().unwrap().data_removed.is_empty());
    link.check(2 * span);
}

async fn revoke_during_replay(app: &Router, pool: &SqlitePool, a: &Viewer, b: &mut Viewer) {
    let size = 2 * MAX_READ;
    let (mut left, mut right) = tokio::join!(a.open(app, size), b.open(app, size));
    let first = left.frame().await.unwrap().unwrap().into_data().unwrap();
    let second = right.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(!first.is_empty() && first.len() < size);
    assert!(!second.is_empty() && second.len() < size);
    let result = sqlx::query("DELETE FROM tokens WHERE token_hash=?")
        .bind(auth::token_hash(&a.token))
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(result.rows_affected(), 1);
    // Wait until both open streams are due for their next access check.
    tokio::time::sleep(Duration::from_millis(1050)).await;
    let (denied, remainder) = tokio::join!(left.frame(), right.collect());
    assert!(denied.unwrap().is_err());
    assert_eq!(
        call(app, &a.watch, &a.token, Some("bytes=0-9"))
            .await
            .status(),
        401
    );
    let mut expected = vec![0; size];
    b.file
        .seek(SeekFrom::Start(b.segment.range.start as u64))
        .unwrap();
    b.file.read_exact(&mut expected).unwrap();
    assert!(second.as_ref() == &expected[..second.len()]);
    assert!(remainder.unwrap().to_bytes().as_ref() == &expected[second.len()..]);
}
