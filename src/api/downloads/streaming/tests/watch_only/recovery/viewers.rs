//! Separate media bodies must retain their own offset, permission and retry state.
use super::*;
use crate::media_source::MAX_READ;

async fn select(app: &Router, list: &str, key: &str) -> String {
    let files = json_response(call(app, list, key, None).await).await;
    format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    )
}

async fn open(app: &Router, watch: &str, key: &str, at: usize, size: usize) -> Body {
    let end = at + 2 * MAX_READ - 1;
    let range = format!("bytes={at}-{end}");
    let reply = call(app, watch, key, Some(&range)).await;
    assert_eq!(reply.status(), 206);
    assert_eq!(
        reply.headers()[header::CONTENT_RANGE],
        format!("bytes {at}-{end}/{size}")
    );
    assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(reply.headers()[header::REFERRER_POLICY], "no-referrer");
    reply.into_body()
}

async fn prefix(body: &mut Body, expected: &[u8]) -> usize {
    let block = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(!block.is_empty() && block.len() <= MAX_READ);
    assert!(block.as_ref() == &expected[..block.len()]);
    block.len()
}

async fn revoke(pool: &SqlitePool, token: &str) {
    let deleted = sqlx::query("DELETE FROM tokens WHERE token_hash=?")
        .bind(auth::token_hash(token))
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);
}

#[tokio::test]
async fn concurrent_viewers_of_one_file_seek_and_sign_out_independently() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    let data: Vec<_> = (0..MAX_READ * 5).map(|i| (i % 251) as u8).collect();
    std::fs::write(base.join("clip.mp4"), &data).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][2]["size"] = json!(data.len());
    let user = auth::testing::user(&pool, "alice", true).await;
    let session = || auth::issue_token(&pool, user.id, auth::TokenKind::Session, "browser");
    let a = session().await.unwrap().1;
    let b = session().await.unwrap().1;
    let viewer = login(&pool, "bob", false).await;
    let (left, right) = tokio::join!(select(&app, POST, &a), select(&app, POST, &b));
    assert!(left != right);

    // Even two devices belonging to one account cannot exchange selectors.
    for (path, key, denied) in [(&left, &b, 404), (&right, &a, 404), (&left, &viewer, 403)] {
        assert_eq!(
            call(&app, path, key, Some("bytes=0-0")).await.status(),
            denied
        );
    }
    assert!(server.passwords.lock().unwrap().is_empty());
    let offset = MAX_READ * 3;
    let (mut first, mut second) = tokio::join!(
        open(&app, &left, &a, 0, data.len()),
        open(&app, &right, &b, offset, data.len())
    );
    let (_, consumed) = tokio::join!(
        prefix(&mut first, &data),
        prefix(&mut second, &data[offset..])
    );

    // Seek in opposite directions with both original bodies still open.
    let (forward, back) = tokio::join!(
        call(&app, &left, &a, Some("bytes=-19")),
        call(&app, &right, &b, Some("bytes=37-55"))
    );
    assert_eq!(forward.status(), 206);
    assert_eq!(back.status(), 206);
    assert_eq!(bytes(forward).await, &data[data.len() - 19..]);
    assert_eq!(bytes(back).await, &data[37..56]);
    revoke(&pool, &a).await;
    // Allow the periodic authorization check on each open body to become due.
    tokio::time::sleep(Duration::from_millis(1050)).await;
    let (denied, remainder) = tokio::join!(first.frame(), second.collect());
    assert!(denied.unwrap().is_err());
    assert!(remainder.unwrap().to_bytes().as_ref() == &data[offset + consumed..]);
    let before = server.passwords.lock().unwrap().len();
    assert_eq!(call(&app, &left, &a, None).await.status(), 401);
    assert_eq!(server.passwords.lock().unwrap().len(), before);
    assert_eq!(
        bytes(call(&app, &right, &b, Some("bytes=89-95")).await).await,
        &data[89..96]
    );
}

#[tokio::test]
async fn concurrent_viewers_keep_late_pieces_and_retries_private() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let a = login(&pool, "alice", true).await;
    let b = login(&pool, "bob", true).await;
    let data: Vec<_> = (1..=4).flat_map(|i| vec![i; MAX_READ]).collect();
    // Each release has the exact piece the other viewer needs. Neither
    // viewer should recover from the other's private watch ticket.
    let start = async |id, name: &str, key: &str, piece: usize| {
        let torrent = grids::single(&data, name, MAX_READ);
        let hash = publish_torrent(&pool, id, torrent, false).await;
        let url = format!("/api/v1/releases/{id}/stream");
        let ticket = json_response(request(&app, "POST", &url, key).await).await;
        let list = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
        let file = place(&root, &fake, &hash, name);
        let mut sparse = data.clone();
        sparse[piece * MAX_READ] = 0;
        std::fs::write(&file, sparse).unwrap();
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] =
            json!(data.len());
        let watch = select(&app, &list, key).await;
        let health = format!("{watch}/health");
        let event = call(&app, &health, key, None).await;
        assert_eq!(event.status(), 200);
        (watch, file, event.into_body())
    };
    let (left, first_file, mut first_events) = start(7, "first.mp4", &a, 1).await;
    let (right, second_file, mut second_events) = start(8, "second.mp4", &b, 3).await;
    assert_eq!(
        call(&app, &format!("{right}/health"), &a, None)
            .await
            .status(),
        404
    );
    assert_eq!(call(&app, &left, &b, None).await.status(), 404);
    let before = server.passwords.lock().unwrap().len();
    let offset = 2 * MAX_READ;
    let (mut first, mut second) = tokio::join!(
        open(&app, &left, &a, 0, data.len()),
        open(&app, &right, &b, offset, data.len())
    );
    let (x, y) = tokio::join!(
        prefix(&mut first, &data),
        prefix(&mut second, &data[offset..])
    );
    assert_eq!((x, y), (MAX_READ, MAX_READ));
    let repair = async |mut body: Body, events: &mut Body, file: std::path::PathBuf, stop: bool| {
        let result = {
            let mut next = std::pin::pin!(body.frame());
            tokio::select! {
                biased;
                event = events.frame() => {
                    assert_eq!(event.unwrap().unwrap().into_data().unwrap(), "data: waiting\n\n");
                    if stop {
                        revoke(&pool, &a).await;
                    }
                    std::fs::write(file, &data).unwrap();
                }
                _ = &mut next => panic!("missing piece must wait for its own download"),
            }
            next.await.unwrap()
        };
        if stop {
            assert!(result.is_err());
        } else {
            let chunk = result.unwrap().into_data().unwrap();
            let start = offset + MAX_READ;
            assert!(!chunk.is_empty());
            assert!(chunk.as_ref() == &data[start..start + chunk.len()]);
            let remainder = body.collect().await.unwrap().to_bytes();
            assert!(remainder.as_ref() == &data[start + chunk.len()..]);
        }
    };
    tokio::join!(
        repair(first, &mut first_events, first_file, true),
        repair(second, &mut second_events, second_file, false)
    );
    assert_eq!(server.passwords.lock().unwrap().len(), before + 2);
    assert_eq!(call(&app, &left, &a, None).await.status(), 401);
    assert_eq!(
        bytes(call(&app, &right, &b, Some("bytes=4-13")).await).await,
        &data[4..14]
    );
    assert!(fake.lock().unwrap().data_removed.is_empty());
}
