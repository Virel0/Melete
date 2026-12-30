use super::*;

#[tokio::test]
async fn listings_and_rejected_requests_stay_private() {
    let pool = db::open_in_memory().await;
    let admin = login(&pool, "alice", true).await;
    let viewer = login(&pool, "bob", false).await;
    let app = routes(pool, None, None);
    let stale = "/api/v1/watch/expired";

    for (path, key, expected) in [
        ("/api/v1/downloads", admin.as_str(), 200),
        (stale, "invalid", 401),
        (stale, viewer.as_str(), 403),
        (POST, admin.as_str(), 409),
    ] {
        let reply = call(&app, path, key, None).await;
        assert_eq!(reply.status(), expected, "{path}");
        let headers = reply.headers();
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "private, no-store",
            "{path}"
        );
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer", "{path}");
    }
}

#[tokio::test]
async fn direct_preview_failures_identify_only_the_stage_in_the_server_log() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, hash, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let list = call(&app, POST, &admin, None).await;
    let data: serde_json::Value = serde_json::from_slice(&bytes(list).await).unwrap();
    let id = data["items"][0]["id"].as_str().unwrap();
    let path = format!("/api/v1/watch/{id}");
    let log = crate::logging::testing::capture("off,melete::preview=debug");
    assert_eq!(call(&app, &path, "invalid", None).await.status(), 401);
    let reply = call(&app, &path, &admin, Some("bytes=2-6")).await;
    assert_eq!(reply.status(), 502);
    let answer: serde_json::Value = serde_json::from_slice(&bytes(reply).await).unwrap();
    assert_eq!(
        answer,
        json!({"error":"the playback source is unavailable"})
    );

    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"] = json!("private-source");
    let head = Request::builder()
        .method("HEAD")
        .uri(&path)
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .header("X-Melete-Check-Gap", "1")
        .body(Body::empty())
        .unwrap();
    let reply = app.oneshot(head).await.unwrap();
    assert_eq!(reply.status(), 502);
    assert!(bytes(reply).await.is_empty());
    let text = log.written.text();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("stage=Open") && text.contains("stage=Lookup"));
    for secret in [
        &admin[..],
        id,
        &hash,
        "bytes=2-6",
        "clip.mp4",
        "hidden",
        "private-source",
    ] {
        assert!(!text.contains(secret));
    }
}
