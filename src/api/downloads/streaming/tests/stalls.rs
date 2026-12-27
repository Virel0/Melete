use super::*;
use std::sync::atomic::Ordering;

#[tokio::test]
#[ignore = "waits longer than the default ten-second SFTP request timeout"]
async fn a_completed_preview_survives_an_eleven_second_interruption() {
    stalled(11_000, false).await;
}

#[tokio::test]
async fn a_revoked_login_never_receives_the_block_waiting_on_sftp() {
    stalled(1_500, true).await;
}

async fn stalled(ms: u32, revoke: bool) {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    let data: Vec<_> = (0..crate::media_source::MAX_READ * 3)
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(base.join("clip.mp4"), &data).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][2]["size"] = json!(data.len());
    let admin = login(&pool, "alice", true).await;
    let list = call(&app, POST, &admin, None).await;
    let items: serde_json::Value = serde_json::from_slice(&bytes(list).await).unwrap();
    let path = format!(
        "/api/v1/watch/{}",
        items["items"][0]["id"].as_str().unwrap()
    );
    let mut body = call(&app, &path, &admin, None).await.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(first.len(), 64 * 1024);
    assert!(first.as_ref() == &data[..first.len()]);
    server.delay_next_ms.store(ms, Ordering::Relaxed);
    if revoke {
        let mut pending = std::pin::pin!(body.frame());
        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut pending)
                .await
                .is_err()
        );
        sqlx::query("DELETE FROM tokens")
            .execute(&pool)
            .await
            .unwrap();
        assert!(pending.await.unwrap().is_err());
    } else {
        let rest = body.collect().await.unwrap().to_bytes();
        assert!(rest.as_ref() == &data[first.len()..]);
    }
    assert_eq!(server.delay_next_ms.load(Ordering::Relaxed), 0);
}
