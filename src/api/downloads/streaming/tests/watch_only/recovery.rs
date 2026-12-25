use super::*;
use http_body_util::BodyExt;

fn place(
    root: &FilePath,
    fake: &deluge::testing::Shared,
    hash: &str,
    name: &str,
) -> std::path::PathBuf {
    place_video(root, fake, hash, name, b"example")
}

fn place_video(
    root: &FilePath,
    fake: &deluge::testing::Shared,
    hash: &str,
    name: &str,
    video: &[u8],
) -> std::path::PathBuf {
    let mut server = fake.lock().unwrap();
    let folder = server.added_options[hash]["download_location"]
        .as_str()
        .unwrap()
        .to_owned();
    let dir = root.join(folder.strip_prefix("/downloads/").unwrap());
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, video).unwrap();
    server.torrents.insert(
        hash.to_owned(),
        json!({
            "save_path":folder,"state":"Downloading","is_finished":false,
            "file_progress":[0.5],"file_priorities":[1],
            "files":[{"index":0,"path":name,"size":video.len()}]
        }),
    );
    file
}

#[tokio::test]
async fn recovery_requires_another_open_verified_stream_in_this_login() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let foreign = publish(&pool, 8, "other.mp4", false).await;
    let donor = publish(&pool, 9, "backup.mp4", false).await;
    let owner = auth::testing::user(&pool, "alice", true).await;
    let login = || auth::issue_token(&pool, owner.id, auth::TokenKind::Session, "browser");
    let admin = login().await.unwrap().1;
    let other = login().await.unwrap().1;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let target = place(&root, &fake, &hash, "clip.mp4");
    std::fs::write(&target, b"examplX").unwrap();
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let read = || call(&app, &watch, &admin, Some("bytes=1-2"));
    assert_eq!(read().await.status(), 503);
    json_response(request(&app, "POST", "/api/v1/releases/8/stream", &other).await).await;
    place(&root, &fake, &foreign, "other.mp4");
    let logins = || server.passwords.lock().unwrap().len();
    let before = logins();
    assert_eq!(read().await.status(), 503);
    assert_eq!(logins(), before + 1);

    let ticket =
        json_response(request(&app, "POST", "/api/v1/releases/9/stream", &admin).await).await;
    let backup = place(&root, &fake, &donor, "backup.mp4");
    let response = read().await;
    assert_eq!(response.status(), 206);
    assert_eq!(bytes(response).await, b"xa");
    assert_eq!(std::fs::read(&target).unwrap(), b"examplX");
    std::fs::write(&backup, b"examplX").unwrap();
    let r = read().await;
    assert_eq!(r.status(), 503);
    assert!(bytes(r).await.is_empty());
    std::fs::write(&backup, b"example").unwrap();
    let row = fake.lock().unwrap().torrents[&donor].clone();
    fake.lock().unwrap().torrents.get_mut(&donor).unwrap()["save_path"] = json!("/downloads");
    assert_eq!(read().await.status(), 503);
    fake.lock().unwrap().torrents.insert(donor.clone(), row);
    sqlx::query("UPDATE downloads SET infohash=?")
        .bind(&donor)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(read().await.status(), 503);
    sqlx::query("DELETE FROM downloads")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(read().await.status(), 206);
    let close = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    assert_eq!(request(&app, "DELETE", &close, &admin).await.status(), 204);
    assert_eq!(read().await.status(), 503);
    assert_eq!(fake.lock().unwrap().added_options.len(), 3);
    assert!(fake.lock().unwrap().data_removed.is_empty());
}

#[tokio::test]
async fn a_long_gap_signs_in_once_and_stops_when_the_other_ticket_closes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let video: Vec<u8> = (0..600_000u32).map(|n| (n / 7) as u8).collect();
    let hash = publish_video(&pool, 7, "clip.mp4", &video, false).await;
    let donor = publish_video(&pool, 9, "backup.mp4", &video, false).await;
    let owner = auth::testing::user(&pool, "alice", true).await;
    let admin = auth::issue_token(&pool, owner.id, auth::TokenKind::Session, "browser")
        .await
        .unwrap()
        .1;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    // Nothing but zeros has arrived in the one being watched.
    place_video(&root, &fake, &hash, "clip.mp4", &vec![0; video.len()]);
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let ticket =
        json_response(request(&app, "POST", "/api/v1/releases/9/stream", &admin).await).await;
    place_video(&root, &fake, &donor, "backup.mp4", &video);
    let logins = || server.passwords.lock().unwrap().len();
    let before = logins();
    let response = call(&app, &watch, &admin, Some("bytes=0-")).await;
    assert_eq!(response.status(), 206);
    assert_eq!(bytes(response).await, video);
    assert_eq!(logins(), before + 2, "one for each torrent");

    let response = call(&app, &watch, &admin, Some("bytes=0-")).await;
    assert_eq!(response.status(), 206);
    let mut body = response.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(first, video[..first.len()]);
    assert!(first.len() < video.len());
    let close = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    assert_eq!(request(&app, "DELETE", &close, &admin).await.status(), 204);
    assert!(body.collect().await.is_err());
}
