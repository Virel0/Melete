use super::*;

async fn probe(app: &Router, watch: &str, key: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri(watch)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header("X-Melete-Check-Gap", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn only_a_fresh_gap_on_this_selector_can_defer_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let other = login(&pool, "bob", true).await;
    let size = 65536;
    let data = vec![1; size * 3];
    let hash = publish_torrent(&pool, 7, grids::single(&data, "clip.mp4", size), false).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let file = place(&root, &fake, &hash, "clip.mp4");
    std::fs::write(&file, vec![0; data.len()]).unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(data.len());
    let pieces = |map| {
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["pieces"] = map;
    };
    pieces(json!([3, 1, 3]));
    let select = || async {
        let files = json_response(call(&app, &path, &admin, None).await).await;
        format!(
            "/api/v1/watch/{}",
            files["items"][0]["id"].as_str().unwrap()
        )
    };
    let watch = select().await;
    let second = select().await;
    let check = || probe(&app, &watch, &admin);
    let read = || call(&app, &watch, &admin, Some("bytes=65536-65536"));
    assert_eq!(check().await.status(), 200);
    assert_eq!(read().await.status(), 503);
    assert_eq!(probe(&app, &watch, &other).await.status(), 404);
    assert_eq!(probe(&app, &second, &admin).await.status(), 200);
    assert_eq!(request(&app, "HEAD", &watch, &admin).await.status(), 200);
    let logins = || server.passwords.lock().unwrap().len();
    let before = logins();
    let pending = check().await;
    assert_eq!(pending.status(), 503);
    assert_eq!(pending.headers()[header::RETRY_AFTER], "2");
    assert_eq!(pending.headers()[header::CACHE_CONTROL], "no-store");
    assert!(bytes(pending).await.is_empty());
    assert_eq!(logins(), before);
    pieces(json!([3, 3, 3]));
    assert_eq!(check().await.status(), 200);
    // A complete map cannot substitute for verification.
    assert_eq!(read().await.status(), 503);
    pieces(json!([3, 2, 3]));
    assert_eq!(check().await.status(), 503);
    // A reload would fail immediately on the following piece.
    pieces(json!([3, 3, 0]));
    assert_eq!(check().await.status(), 503);
    assert_eq!(check().await.status(), 200);
    // A fresh failure must be invalidated by a successful direct GET.
    assert_eq!(read().await.status(), 503);
    std::fs::write(&file, &data).unwrap();
    let reply = read().await;
    assert_eq!(reply.status(), 206);
    assert_eq!(bytes(reply).await, [1]);
    assert_eq!(check().await.status(), 200);
    std::fs::write(&file, vec![0; data.len()]).unwrap();
    assert_eq!(read().await.status(), 503);
    pieces(json!([3, 0, 9]));
    assert_eq!(check().await.status(), 200);
    assert_eq!(read().await.status(), 503);
    pieces(json!([3, 0, 3]));
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["save_path"] = json!("/downloads/moved");
    assert_eq!(check().await.status(), 404);
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
    assert_eq!(check().await.status(), 404);
}
