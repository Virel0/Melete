use super::*;
use crate::media_source::MAX_READ;

#[derive(Clone, Copy, PartialEq)]
enum DuringGap {
    Arrives,
    Sparse,
    Corrupt,
    Stalled,
    Paused,
    Moved,
    Revoked,
    Stopped,
    Cancelled,
}

#[tokio::test]
async fn a_late_piece_keeps_the_same_response_and_login_but_only_once() {
    exercise(DuringGap::Arrives).await;
    exercise(DuringGap::Sparse).await;
}

#[tokio::test]
async fn a_corrupt_piece_still_breaks_the_stream() {
    exercise(DuringGap::Corrupt).await;
}

#[tokio::test]
async fn a_slow_reread_cannot_extend_the_extra_wait() {
    exercise(DuringGap::Stalled).await;
}

#[tokio::test]
async fn pausing_or_moving_the_download_prevents_a_retry() {
    exercise(DuringGap::Paused).await;
    exercise(DuringGap::Moved).await;
}

#[tokio::test]
async fn a_revoked_login_or_stopped_stream_cannot_resume() {
    exercise(DuringGap::Revoked).await;
    exercise(DuringGap::Stopped).await;
}

#[tokio::test]
async fn dropping_the_body_cancels_the_recheck() {
    exercise(DuringGap::Cancelled).await;
}

#[tokio::test]
async fn two_mib_pieces_resume_once_after_verified_playback() {
    exercise_width(DuringGap::Arrives, 2 * 1024 * 1024).await;
    exercise_width(DuringGap::Sparse, 2 * 1024 * 1024).await;
}

#[tokio::test]
async fn a_large_retry_fails_on_a_bad_last_byte_or_slow_reread() {
    exercise_width(DuringGap::Corrupt, 2 * 1024 * 1024).await;
    exercise_width(DuringGap::Stalled, 2 * 1024 * 1024).await;
}

#[tokio::test]
async fn a_large_retry_respects_revocation_and_cancellation() {
    exercise_width(DuringGap::Revoked, 2 * 1024 * 1024).await;
    exercise_width(DuringGap::Cancelled, 2 * 1024 * 1024).await;
}

async fn exercise(action: DuringGap) {
    exercise_width(action, PIECE).await;
}

async fn first_block(body: &mut Body, data: &[u8]) {
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(first.as_ref() == &data[..MAX_READ]);
    let mut consumed = MAX_READ;
    while consumed < data.len() {
        let next = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(next.as_ref(), &data[consumed..consumed + next.len()]);
        consumed += next.len();
    }
    assert_eq!(consumed, data.len());
}

async fn exercise_width(action: DuringGap, width: usize) {
    let span = width.max(MAX_READ);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let data: Vec<_> = (0..span * 3).map(|i| (i % 251) as u8).collect();
    let torrent = grids::single(&data, "clip.mp4", width);
    let hash = publish_torrent(&pool, 7, torrent, false).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let file = place(&root, &fake, &hash, "clip.mp4");
    let mut initial = data[..span].to_vec();
    if action == DuringGap::Sparse {
        initial.resize(data.len(), 0);
    }
    std::fs::write(&file, initial).unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(data.len());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let mut events = call(&app, &format!("{watch}/health"), &admin, None)
        .await
        .into_body();
    let initial_logins = server.passwords.lock().unwrap().len();
    let response = call(&app, &watch, &admin, Some("bytes=0-")).await;
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let mut body = response.into_body();
    first_block(&mut body, &data[..span]).await;
    let checks = || {
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|v| *v == "core.get_torrents_status")
            .count()
    };
    let before = checks();
    let mut next = Box::pin(body.frame());
    // The ordinary verification must have failed before we write the new piece.
    tokio::select! {
        _ = &mut next => panic!("response ended before the piece could arrive"),
        event = events.frame() => {
            assert_eq!(event.unwrap().unwrap().into_data().unwrap(), "data: waiting\n\n");
        }
    }
    if action == DuringGap::Cancelled {
        drop(next);
        drop(body);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert_eq!(checks(), before);
        return;
    }
    // Let the second block arrive but leave another hole in the third.
    let mut available = data[..span * 2].to_vec();
    match action {
        DuringGap::Paused => {
            fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["state"] = json!("Paused")
        }
        DuringGap::Moved => {
            fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["save_path"] =
                json!("/downloads/elsewhere")
        }
        DuringGap::Revoked => {
            sqlx::query("DELETE FROM tokens")
                .execute(&pool)
                .await
                .unwrap();
        }
        DuringGap::Stopped => {
            assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204)
        }
        DuringGap::Stalled => {
            // The new bytes are valid but waiting three more seconds for
            // them would exceed the shared budget for the wait and reread.
            server
                .delay_next_ms
                .store(3000, std::sync::atomic::Ordering::Relaxed);
        }
        DuringGap::Corrupt => available[span + width - 1] ^= 1,
        _ => {}
    }
    std::fs::write(&file, available).unwrap();
    let chunk = next.await.unwrap();
    let failure = if matches!(action, DuringGap::Arrives | DuringGap::Sparse) {
        let mut received = chunk.unwrap().into_data().unwrap().to_vec();
        while received.len() < span {
            let frame = body.frame().await.unwrap().unwrap().into_data().unwrap();
            received.extend_from_slice(&frame);
        }
        assert!(received == data[span..span * 2]);
        body.frame().await.unwrap().unwrap_err()
    } else {
        chunk.unwrap_err()
    };
    let message = format!("{failure:?}");
    for private in ["clip.mp4", "melete-watch-", "/downloads", &admin, &hash] {
        assert!(!message.contains(private));
    }
    let live = !matches!(action, DuringGap::Revoked | DuringGap::Stopped);
    assert_eq!(checks() - before, usize::from(live));
    assert_eq!(server.passwords.lock().unwrap().len(), initial_logins + 1);
    assert!(fake.lock().unwrap().data_removed.is_empty());
}
