use super::*;

fn place(
    root: &FilePath,
    fake: &deluge::testing::Shared,
    hash: &str,
    name: &str,
) -> std::path::PathBuf {
    let mut server = fake.lock().unwrap();
    let folder = server.added_options[hash]["download_location"]
        .as_str()
        .unwrap()
        .to_owned();
    let dir = root.join(folder.strip_prefix("/downloads/").unwrap());
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, b"example").unwrap();
    server.torrents.insert(
        hash.to_owned(),
        json!({
            "save_path":folder,"state":"Downloading","is_finished":false,
            "file_progress":[0.5],"file_priorities":[1],
            "files":[{"index":0,"path":name,"size":7}]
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
async fn adjacent_gaps_share_one_login_but_recheck_the_donor_after_each_block() {
    const BLOCK: usize = crate::media_source::MAX_READ;
    let data: Vec<_> = (0..BLOCK + 16384).map(|i| (i % 251) as u8).collect();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let mut paths = vec![];
    for (id, name) in [(7, "clip.mp4"), (8, "backup.mp4")] {
        let hash = publish_bytes(&pool, id, name, false, &data).await;
        let start = format!("/api/v1/releases/{id}/stream");
        let ticket = json_response(request(&app, "POST", &start, &admin).await).await;
        paths.push(format!("{LIST}/{}", ticket["id"].as_str().unwrap()));
        let file = place(&root, &fake, &hash, name);
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["size"] =
            json!(data.len());
        if id == 7 {
            std::fs::write(&file, vec![0; data.len()]).unwrap();
        } else {
            std::fs::write(&file, &data).unwrap();
        }
    }
    let files = json_response(call(&app, &paths[0], &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let logins = || server.passwords.lock().unwrap().len();
    let initial = logins();
    let response = call(&app, &watch, &admin, None).await;
    assert_eq!(response.status(), 200);
    assert!(bytes(response).await == data);
    assert_eq!(logins() - initial, 1);
    let response = call(&app, &watch, &admin, None).await;
    assert_eq!(response.status(), 200);
    assert_eq!(logins() - initial, 2);
    let mut body = response.into_body();
    assert_eq!(
        body.frame().await.unwrap().unwrap().into_data().unwrap(),
        &data[..BLOCK]
    );
    assert_eq!(
        request(&app, "DELETE", &paths[1], &admin).await.status(),
        204
    );
    assert!(body.collect().await.is_err());
    assert_eq!(logins() - initial, 2);
}
