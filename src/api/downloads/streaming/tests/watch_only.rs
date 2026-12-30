mod suggestions;
use super::*;
use serde_json::Value;
mod recovery;

pub(super) const START: &str = "/api/v1/releases/7/stream";
pub(super) const LIST: &str = "/api/v1/streams";

pub(super) async fn request(app: &Router, method: &str, path: &str, key: &str) -> Response {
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

pub(super) async fn json_response(response: Response) -> Value {
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    serde_json::from_slice(&bytes(response).await).unwrap()
}

pub(super) async fn release(pool: &SqlitePool, revoke_during_fetch: bool) -> String {
    publish(pool, 7, "clip.mp4", revoke_during_fetch).await
}

async fn publish(pool: &SqlitePool, id: i64, name: &str, revoke_during_fetch: bool) -> String {
    publish_bytes(pool, id, name, revoke_during_fetch, b"example").await
}

async fn publish_bytes(
    pool: &SqlitePool,
    id: i64,
    name: &str,
    revoke_during_fetch: bool,
    data: &[u8],
) -> String {
    let mut torrent = format!(
        "d4:infod6:lengthi{}e4:name{}:{name}12:piece lengthi16384e6:pieces{}:",
        data.len(),
        name.len(),
        data.len().div_ceil(16384) * 20
    )
    .into_bytes();
    for piece in data.chunks(16384) {
        torrent.extend_from_slice(&sha1::Sha1::digest(piece));
    }
    torrent.extend_from_slice(b"ee");
    publish_torrent(pool, id, torrent, revoke_during_fetch).await
}

async fn publish_torrent(
    pool: &SqlitePool,
    id: i64,
    torrent: Vec<u8>,
    revoke_during_fetch: bool,
) -> String {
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
        "INSERT OR IGNORE INTO searches (id,wanted_movie_id,searched_at,indexers) VALUES(1,1,0,'[]')",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO release_decisions(id,search_id,title,download_url,accepted,decision) VALUES(?,1,'Example',?,1,'{}')")
        .bind(id).bind(link).execute(pool).await.unwrap();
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
        request(
            &app,
            "POST",
            &format!("{START}?cleanup=true&cleanup=false"),
            &admin
        )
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
        json!({"enabled":true,"cleanup":true,"items":[{"title":"Example","id":id,"cleanup":false}]})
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

pub(super) fn seeded() -> Value {
    json!({"state":"Seeding","is_finished":true,"time_added":500.0,"label":"",
        "files":[{"path":"clip.mp4","size":7,"index":0}],"progress":100.0,
        "seeding_time":40,"ratio":1.2,"file_progress":[1.0],"file_priorities":[1],
        "move_completed":false,"stop_at_ratio":false,"stop_ratio":2.0})
}

#[tokio::test]
async fn cleanup_is_opt_in_and_bound_to_the_owner_and_original_file_table() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    let other = login(&pool, "bob", true).await;
    let start = format!("{START}?cleanup=true");
    fake.lock().unwrap().torrents.clear();
    for (option, status) in [
        (START, seeded()),
        (start.as_str(), {
            let mut row = seeded();
            row["files"][0]["path"] = json!("other.mp4");
            row
        }),
    ] {
        fake.lock().unwrap().watch_next = Some(status);
        let ticket = json_response(request(&app, "POST", option, &admin).await).await;
        assert_eq!(ticket["cleanup"], false);
        let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
        assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
        assert!(fake.lock().unwrap().torrents.remove(&hash).is_some());
    }
    fake.lock().unwrap().watch_next = Some(seeded());
    let ticket = json_response(request(&app, "POST", &start, &admin).await).await;
    let id = ticket["id"].as_str().unwrap();
    let path = format!("{LIST}/{id}");
    assert_eq!(ticket, json!({"id":id,"cleanup":true}));
    let listed = json_response(call(&app, LIST, &admin, None).await).await;
    assert_eq!(listed["items"][0]["cleanup"], true);
    let folder = fake.lock().unwrap().torrents[&hash]["save_path"]
        .as_str()
        .unwrap()
        .to_owned();
    let temp = root.join(folder.strip_prefix("/downloads/").unwrap());
    std::fs::create_dir(&temp).unwrap();
    let file = temp.join("clip.mp4");
    std::fs::write(&file, b"example").unwrap();
    let choices = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        choices["items"][0]["id"].as_str().unwrap()
    );
    let pending = call(&app, &watch, &admin, Some("bytes=1-2")).await;
    assert_eq!(pending.status(), 206);
    assert_eq!(request(&app, "DELETE", &path, &other).await.status(), 404);
    assert!(fake.lock().unwrap().data_removed.is_empty());
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
    assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 404);
    assert_eq!(
        json_response(call(&app, LIST, &admin, None).await).await["items"],
        json!([])
    );
    assert!(fake.lock().unwrap().data_removed.is_empty());
    assert!(pending.into_body().collect().await.is_err());
    tokio::time::timeout(Duration::from_secs(10), async {
        while fake.lock().unwrap().data_removed.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let fake = fake.lock().unwrap();
    assert_eq!(fake.data_removed, [hash]);
    assert_eq!(
        fake.calls
            .iter()
            .filter(|s| *s == "core.remove_torrent")
            .count(),
        1
    );
    assert_eq!(
        std::fs::read(file).unwrap(),
        b"example",
        "SFTP is read-only"
    );
}

#[tokio::test]
async fn cleanup_refuses_changed_shared_unseeded_or_adopted_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (_app, fake, _server, _, p) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at, tracker, seed_ratio, seed_hours)
         VALUES (2, 'Closed', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'private', 1.0, 10.0);
         UPDATE release_decisions SET indexer_id=2",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (mut target, bytes) = downloads::prepare_stream(&pool, &p, 7, true)
        .await
        .unwrap()
        .unwrap();
    fake.lock().unwrap().watch_next = Some(seeded());
    p.deluge.start_stream(&target, &bytes, None).await.unwrap();
    let second = "1".repeat(40);
    fake.lock().unwrap().torrents.get_mut(&second).unwrap()["save_path"] = json!("/elsewhere");
    target.enable_cleanup(&p).await;
    assert!(target.cleanup_enabled());
    let temp = root.join(target.folder.strip_prefix("/downloads/").unwrap());
    std::fs::create_dir(&temp).unwrap();
    let file = temp.join("clip.mp4");
    let other = root.join("other");
    std::fs::write(&other, b"example").unwrap();
    std::os::unix::fs::symlink(&other, &file).unwrap();
    let denied = || target.cleanup(&pool, &p, async { panic!("unexpected cleanup claim") });
    assert!(denied().await.is_none());
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, b"short").unwrap();
    assert!(denied().await.is_none());
    std::fs::write(&file, b"example").unwrap();
    let extra = temp.join("extra");
    std::fs::write(&extra, b"private").unwrap();
    assert!(denied().await.is_none());
    std::fs::remove_file(extra).unwrap();
    let status = fake.lock().unwrap().torrents[&hash].clone();
    let set = |row| {
        fake.lock().unwrap().torrents.insert(hash.clone(), row);
    };
    for (field, value) in [
        ("save_path", json!("/elsewhere")),
        ("time_added", json!(501.0)),
        ("move_completed", json!(true)),
        ("label", json!("melete")),
        ("state", json!("Paused")),
        ("is_finished", json!(false)),
        ("stop_at_ratio", json!(true)),
        ("ratio", json!(0.2)),
        ("seeding_time", json!(null)),
        ("file_progress", json!([0.99])),
        ("file_priorities", json!([0])),
        ("files", json!([{"index":0,"path":"../other","size":7}])),
        ("files", json!([{"index":1,"path":"clip.mp4","size":7}])),
    ] {
        let mut row = status.clone();
        row[field] = value;
        set(row);
        assert!(denied().await.is_none());
    }
    set(status);
    for path in [
        "/downloads".to_owned(),
        target.folder.clone(),
        format!("{}/child", target.folder),
        "/elsewhere/../downloads".into(),
    ] {
        fake.lock().unwrap().torrents.get_mut(&second).unwrap()["save_path"] = json!(path);
        assert!(denied().await.is_none());
    }
    fake.lock().unwrap().torrents.get_mut(&second).unwrap()["save_path"] = json!("/elsewhere");
    fake.lock().unwrap().ignores_filters = true;
    assert!(denied().await.is_none());
    fake.lock().unwrap().ignores_filters = false;
    for hosts in [
        json!([]),
        json!([["another", "127.0.0.1", 58846, "localclient"]]),
        json!([
            ["c43373b0", "127.0.0.1", 58846, "localclient"],
            ["other", "host", 58846, "user"]
        ]),
    ] {
        fake.lock().unwrap().hosts = Some(hosts);
        assert!(denied().await.is_none());
    }
    fake.lock().unwrap().hosts = None;
    sqlx::query("UPDATE downloads SET infohash=?")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    assert!(denied().await.is_none());
    sqlx::query("UPDATE downloads SET infohash=?")
        .bind(&second)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE indexers SET seed_ratio=2.0")
        .execute(&pool)
        .await
        .unwrap();
    assert!(denied().await.is_none());
    sqlx::query("UPDATE indexers SET seed_ratio=1.0")
        .execute(&pool)
        .await
        .unwrap();
    assert!(target.cleanup(&pool, &p, async { false }).await.is_none());
    assert!(fake.lock().unwrap().data_removed.is_empty());
    assert!(target.cleanup(&pool, &p, async { true }).await.is_some());
    assert_eq!(fake.lock().unwrap().data_removed, [hash]);
    assert_eq!(std::fs::read(other).unwrap(), b"example");
}

#[tokio::test]
async fn shared_parent_declines_cleanup_without_blocking_the_stream_or_holding_a_slot() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let hash = release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    for _ in 0..5 {
        fake.lock().unwrap().watch_next = Some(seeded());
        let ticket =
            json_response(request(&app, "POST", &format!("{START}?cleanup=true"), &admin).await)
                .await;
        assert_eq!(ticket["cleanup"], false);
        let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
        let items = json_response(request(&app, "GET", LIST, &admin).await).await;
        assert_eq!(items["items"][0]["cleanup"], false);
        assert!(!items.to_string().contains("/downloads"));
        assert_eq!(request(&app, "GET", &path, &admin).await.status(), 200);
        assert_eq!(request(&app, "DELETE", &path, &admin).await.status(), 204);
        let mut state = fake.lock().unwrap();
        assert!(state.data_removed.is_empty());
        assert!(state.torrents.remove(&hash).is_some());
    }
}
