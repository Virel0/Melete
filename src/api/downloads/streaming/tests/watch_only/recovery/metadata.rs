use super::*;

fn movie() -> Vec<u8> {
    let mut data = b"\0\0\0\x10ftypisom\0\0\0\0".to_vec();
    let end = 24 * PIECE + 123;
    data.extend_from_slice(&((end - data.len()) as u32).to_be_bytes());
    data.extend_from_slice(b"mdat");
    data.resize(end, 9);
    data.extend_from_slice(b"\0\0\0\x10moov\0\0\0\x08free");
    data
}

#[tokio::test]
async fn opening_an_mp4_can_hint_at_the_index_before_the_player_seeks() {
    check_opening("clip.mp4", true).await;
}

#[tokio::test]
async fn the_mp4_prediction_requires_both_opt_in_and_the_right_file_type() {
    check_opening("clip.mp4", false).await;
    check_opening("clip.mkv", true).await;
}

async fn check_opening(name: &str, enabled: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (original, fake, _server, _, mut p) = setup(dir.path(), &pool).await;
    drop(original);
    Arc::get_mut(&mut p).unwrap().deluge.playhead = enabled;
    fake.lock().unwrap().plugins.push("MeletePlayhead".into());
    let app = routes(pool.clone(), Some(p), None);
    let data = movie();
    let hash = publish_bytes(&pool, 7, name, false, &data).await;
    let admin = login(&pool, "alice", true).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let file = place(&root, &fake, &hash, name);
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(data.len());
    let mut partial = data.clone();
    partial[24 * PIECE..].fill(0);
    std::fs::write(&file, &partial).unwrap();
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let open = || call(&app, &watch, &admin, Some("bytes=0-4095"));

    if !enabled || name == "clip.mkv" {
        assert_eq!(bytes(open().await).await, &data[..4096]);
        assert!(fake.lock().unwrap().hints.is_empty());
        return;
    }
    assert_eq!(request(&app, "HEAD", &watch, &admin).await.status(), 200);
    let other = login(&pool, "bob", true).await;
    assert_eq!(call(&app, &watch, &other, None).await.status(), 404);
    assert_eq!(
        bytes(call(&app, &watch, &admin, Some("bytes=1-4095")).await).await,
        &data[1..4096]
    );
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["state"] = json!("Paused");
    assert_eq!(bytes(open().await).await, &data[..4096]);
    assert!(fake.lock().unwrap().hints.is_empty());
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["state"] = json!("Downloading");

    for _ in 0..2 {
        let reply = open().await;
        assert_eq!(reply.status(), 206);
        assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(bytes(reply).await, &data[..4096]);
    }
    {
        let server = fake.lock().unwrap();
        assert_eq!(server.hints.len(), 1);
        let hint = &server.hints[0];
        assert_eq!(hint[0], hash);
        assert_eq!(hint[2], 0);
        assert_eq!(hint[3], 24);
        assert!(!hint.to_string().contains("clip.mp4"));
    }

    let seek = || call(&app, &watch, &admin, Some("bytes=-16"));
    let waiting = seek().await;
    assert_eq!(waiting.status(), 503);
    assert!(bytes(waiting).await.is_empty());
    std::fs::write(&file, &data).unwrap();
    assert_eq!(bytes(seek().await).await, &data[data.len() - 16..]);
}
