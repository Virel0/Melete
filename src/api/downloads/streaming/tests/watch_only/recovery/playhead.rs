//! An older body can still be polled after the browser has sought elsewhere.
use super::*;
use crate::media_source::MAX_READ;

#[tokio::test]
async fn only_the_latest_seek_may_claim_a_deadline_on_this_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (original, fake, _server, _, mut p) = setup(dir.path(), &pool).await;
    drop(original);
    Arc::get_mut(&mut p).unwrap().deluge.playhead = true;
    let app = routes(pool.clone(), Some(p), None);
    let data = vec![7; MAX_READ * 12];
    let torrent = grids::single(&data, "clip.mp4", MAX_READ);
    let hash = publish_torrent(&pool, 7, torrent, false).await;
    let admin = login(&pool, "alice", true).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let file = place(&root, &fake, &hash, "clip.mp4");
    let mut sparse = data.clone();
    sparse[MAX_READ..2 * MAX_READ].fill(0);
    sparse[10 * MAX_READ..].fill(0);
    std::fs::write(&file, &sparse).unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] = json!(data.len());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let mut old = call(&app, &watch, &admin, Some("bytes=0-"))
        .await
        .into_body();
    let first = old.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(first.as_ref() == &data[..MAX_READ]);

    // A successful seek must invalidate the old response before it has
    // any reason to send its own hint, including for a late body poll.
    let good = format!("bytes={0}-{0}", 8 * MAX_READ);
    let reply = call(&app, &watch, &admin, Some(&good)).await;
    assert_eq!(bytes(reply).await, [7]);
    assert!(old.frame().await.unwrap().is_err());
    assert!(fake.lock().unwrap().hints.is_empty());

    let seek = format!("bytes={0}-{0}", 10 * MAX_READ + 13);
    let read = || call(&app, &watch, &admin, Some(&seek));
    let blocked = read().await;
    assert_eq!(blocked.status(), 503);
    assert!(bytes(blocked).await.is_empty());
    assert_eq!(read().await.status(), 503);
    std::fs::write(&file, data).unwrap();
    assert_eq!(bytes(read().await).await, [7]);
    let server = fake.lock().unwrap();
    assert_eq!(server.hints.len(), 1);
    assert_eq!(server.hints[0][3], 10);
    assert!(server.option_updates.is_empty());
}
