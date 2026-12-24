use super::*;
use serde_json::Value;
const START: &str = "/api/v1/releases/7/stream";
const LIST: &str = "/api/v1/streams";

async fn request(app: &Router, method: &str, path: &str, key: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn json_response(response: Response) -> Value {
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    serde_json::from_slice(&bytes(response).await).unwrap()
}

async fn release(pool: &SqlitePool, revoke_during_fetch: bool) -> String {
    let mut torrent =
        b"d4:infod6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:".to_vec();
    torrent.extend_from_slice(&sha1::Sha1::digest(b"example"));
    torrent.extend_from_slice(b"ee");
    let hash = deluge::torrent_hash(&torrent).unwrap();
    let database = pool.clone();
    let feed = Router::new().fallback(move || {
        let bytes = torrent.clone();
        let database = database.clone();
        async move {
            if revoke_during_fetch {
                sqlx::query("DELETE FROM tokens")
                    .execute(&database)
                    .await
                    .unwrap();
            }
            bytes
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let link = format!("http://{}/secret-link", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, feed).await.unwrap() });
    sqlx::query(
        "INSERT INTO searches (id,wanted_movie_id,searched_at,indexers) VALUES(1,1,0,'[]')",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO release_decisions(id,search_id,title,download_url,accepted,decision) VALUES(7,1,'Example',?,1,'{}')")
        .bind(link).execute(pool).await.unwrap();
    hash
}

#[tokio::test]
async fn only_an_uncapped_admin_can_submit_a_new_verified_torrent() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    let viewer = login(&pool, "bob", false).await;
    let capped = app.clone().layer(Extension(VideoLimit(Some(1))));
    for (app, key, code) in [
        (&app, "bad", 401),
        (&app, &viewer, 403),
        (&capped, &admin, 403),
        (&routes(pool.clone(), None, None), &admin, 409),
    ] {
        assert_eq!(request(app, "POST", START, key).await.status(), code);
    }
    assert_eq!(
        request(&app, "POST", &format!("{START}?cleanup=true"), &admin)
            .await
            .status(),
        400
    );
    assert!(fake.lock().unwrap().calls.is_empty());
    let response = request(&app, "POST", START, &admin).await;
    assert_eq!(response.status(), 502);
    let err = String::from_utf8(bytes(response).await).unwrap();
    for private in ["Completed", "secret-link", "127.0.0.1", &hash] {
        assert!(!err.contains(private));
    }
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let folder = format!("/downloads/melete-watch-{}", "a".repeat(32));
    fake.lock()
        .unwrap()
        .torrents
        .insert(hash.clone(), json!({"save_path":folder}));
    assert_eq!(request(&app, "POST", START, &admin).await.status(), 409);
    fake.lock().unwrap().torrents.remove(&hash);
    sqlx::query("UPDATE downloads SET infohash=?")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(request(&app, "POST", START, &admin).await.status(), 409);
    sqlx::query("UPDATE release_decisions SET download_url=?")
        .bind(format!("magnet:?xt=urn:btih:{hash}"))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(request(&app, "POST", START, &admin).await.status(), 409);
    assert!(fake.lock().unwrap().added_options.is_empty());
}

#[tokio::test]
async fn owner_can_stream_verified_bytes_and_revoke_even_an_open_response() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, p) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let owner = auth::testing::user(&pool, "alice", true).await;
    let login = || auth::issue_token(&pool, owner.id, auth::TokenKind::Session, "browser");
    let admin = login().await.unwrap().1;
    let other = login().await.unwrap().1;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let id = ticket["id"].as_str().unwrap();
    assert_eq!(id.len(), 32);
    assert_eq!(ticket, json!({"id":id,"cleanup":false}));
    let path = format!("{LIST}/{id}");
    let options = fake.lock().unwrap().added_options[&hash].clone();
    let folder = options["download_location"].as_str().unwrap();
    assert!(folder.starts_with("/downloads/melete-watch-") && deluge::streaming::reserved(folder));
    assert_eq!(options["move_completed"], false);
    assert_eq!(options["sequential_download"], true);
    let listed = json_response(call(&app, LIST, &admin, None).await).await;
    assert_eq!(
        listed,
        json!({"enabled":true,"items":[{"title":"Example","id":id,"cleanup":false}]})
    );
    assert_eq!(
        json_response(call(&app, LIST, &other, None).await).await["items"],
        json!([])
    );
    assert_eq!(call(&app, &path, &other, None).await.status(), 404);
    assert_eq!(request(&app, "DELETE", &path, &other).await.status(), 404);
    let restarted = routes(pool.clone(), Some(p.clone()), None);
    assert_eq!(call(&restarted, &path, &admin, None).await.status(), 404);
    let mapped = p.seedbox.as_ref().unwrap().sftp_path(folder).unwrap();
    let base = dir.path().join(mapped.trim_start_matches('/'));
    std::fs::create_dir(&base).unwrap();
    let file = base.join("clip.mp4");
    std::fs::write(&file, b"example").unwrap();
    let status = json!({"save_path":folder,"state":"Downloading","is_finished":false,"file_progress":[0.8],
        "file_priorities":[1],"files":[{"index":0,"path":"clip.mp4","size":7}]});
    fake.lock()
        .unwrap()
        .torrents
        .insert(hash.clone(), status.clone());
    let choices = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        choices["items"][0]["id"].as_str().unwrap()
    );
    let play = || call(&app, &watch, &admin, Some("bytes=1-2"));
    assert_eq!(call(&app, &watch, &other, None).await.status(), 404);
    assert_eq!(bytes(play().await).await, b"xa");
    std::fs::write(&file, b"examplX").unwrap();
    assert_eq!(play().await.status(), 503);
    std::fs::write(&file, b"example").unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["save_path"] = json!("/downloads");
    assert_eq!(play().await.status(), 404);
    fake.lock().unwrap().torrents.insert(hash.clone(), status);
    let pending = play().await;
    assert_eq!(pending.status(), 206);
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
    assert!(pending.into_body().collect().await.is_err());
    assert_eq!(play().await.status(), 404);
    assert_eq!(call(&app, &path, &admin, None).await.status(), 404);
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 404);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM downloads WHERE infohash=?")
        .bind(&hash)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    let fake = fake.lock().unwrap();
    assert_eq!(
        fake.calls
            .iter()
            .filter(|m| m.as_str() == "core.add_torrent_file")
            .count(),
        1
    );
    assert!(fake.torrents.contains_key(&hash) && fake.data_removed.is_empty() && file.exists());
}

#[tokio::test]
async fn losing_the_login_during_fetch_prevents_submission() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    release(&pool, true).await;
    let admin = login(&pool, "alice", true).await;
    assert_eq!(request(&app, "POST", START, &admin).await.status(), 404);
    assert!(fake.lock().unwrap().added_options.is_empty());
}

#[tokio::test]
async fn unexpected_deluge_identity_never_grants_a_ticket_or_triggers_removal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    fake.lock().unwrap().name_next = Some("2".repeat(40));
    assert_eq!(request(&app, "POST", START, &admin).await.status(), 502);
    assert_eq!(
        json_response(call(&app, LIST, &admin, None).await).await["items"],
        json!([])
    );
    let fake = fake.lock().unwrap();
    assert!(fake.torrents.contains_key(&"2".repeat(40)) && fake.data_removed.is_empty());
}
