use super::*;

async fn frame(body: &mut Body) -> Option<Vec<u8>> {
    tokio::time::timeout(Duration::from_secs(4), body.frame())
        .await
        .unwrap()
        .map(|f| f.unwrap().into_data().unwrap().to_vec())
}

#[tokio::test]
async fn health_is_bound_to_one_login_and_not_a_media_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let donor = publish(&pool, 9, "backup.mp4", false).await;
    let owner = auth::testing::user(&pool, "alice", true).await;
    let token = || auth::issue_token(&pool, owner.id, auth::TokenKind::Session, "browser");
    let admin = token().await.unwrap().1;
    let other = token().await.unwrap().1;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let target = place(&root, &fake, &hash, "clip.mp4");
    std::fs::write(&target, b"examplX").unwrap();
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let health = format!("{watch}/health");
    let capped = app.clone().layer(Extension(VideoLimit(Some(1))));
    let before = fake.lock().unwrap().calls.len();
    let connections = server.passwords.lock().unwrap().len();
    assert_eq!(call(&capped, &health, &admin, None).await.status(), 403);
    assert_eq!(call(&app, &health, &other, None).await.status(), 404);
    let response = call(&app, &health, &admin, None).await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    let mut body = response.into_body();
    assert_eq!(call(&app, &health, &admin, None).await.status(), 503);
    assert_eq!(fake.lock().unwrap().calls.len(), before);
    assert_eq!(server.passwords.lock().unwrap().len(), connections);

    let read = || call(&app, &watch, &admin, Some("bytes=1-2"));
    assert_eq!(read().await.status(), 503);
    assert_eq!(frame(&mut body).await.unwrap(), b"data: waiting\n\n");
    json_response(request(&app, "POST", "/api/v1/releases/9/stream", &admin).await).await;
    let backup = place(&root, &fake, &donor, "backup.mp4");
    assert_eq!(read().await.status(), 206);
    assert_eq!(frame(&mut body).await.unwrap(), b"data: recovered\n\n");
    std::fs::write(backup, b"examplY").unwrap();
    assert_eq!(read().await.status(), 503);
    assert_eq!(frame(&mut body).await.unwrap(), b"data: waiting\n\n");

    drop(body);
    let mut next = call(&app, &health, &admin, None).await.into_body();
    assert_eq!(read().await.status(), 503);
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
    assert!(frame(&mut next).await.is_none());
    assert_eq!(call(&app, &health, &admin, None).await.status(), 404);
}

#[tokio::test]
async fn health_drops_a_queued_outcome_when_the_login_is_revoked() {
    revoked_observer(true).await;
}

#[tokio::test]
async fn a_quiet_observer_closes_after_revocation_without_needing_another_read() {
    revoked_observer(false).await;
}

async fn revoked_observer(queued: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let target = place(&root, &fake, &hash, "clip.mp4");
    std::fs::write(&target, b"examplX").unwrap();
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let health = format!("{watch}/health");
    let response = call(&app, &health, &admin, None).await;
    assert_eq!(response.status(), 200);
    let mut body = response.into_body();
    if queued {
        assert_eq!(
            call(&app, &watch, &admin, Some("bytes=0-0")).await.status(),
            503
        );
    }
    sqlx::query("DELETE FROM tokens")
        .execute(&pool)
        .await
        .unwrap();
    if queued {
        assert!(frame(&mut body).await.is_none());
        return;
    }
    // The keepalive comment can race the first idle check. No label may follow it.
    tokio::time::timeout(Duration::from_secs(22), async {
        while let Some(packet) = body.frame().await {
            let data = packet.unwrap().into_data().unwrap();
            assert!(data.starts_with(b":"));
        }
    })
    .await
    .expect("the idle check should release the observer");
}
