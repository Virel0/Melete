use super::*;
use crate::{auth, config::Secret, db, deluge, seedbox};
use axum::body::Body;
use http_body_util::BodyExt;
use tower::ServiceExt;

mod privacy;
mod stalls;

const POST: &str = "/api/v1/downloads/1/preview";

async fn login(pool: &SqlitePool, name: &str, admin: bool) -> String {
    let u = auth::testing::user(pool, name, admin).await;
    auth::issue_token(pool, u.id, auth::TokenKind::Session, "browser")
        .await
        .unwrap()
        .1
}
async fn call(app: &Router, path: &str, key: &str, range: Option<&str>) -> Response {
    let mut builder = Request::builder()
        .method(if path == POST { "POST" } else { "GET" })
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {key}"));
    if let Some(r) = range {
        builder = builder.header(header::RANGE, r)
    }
    app.clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}
async fn bytes(r: Response) -> Vec<u8> {
    r.into_body().collect().await.unwrap().to_bytes().to_vec()
}
#[tokio::test]
async fn require_uncapped_admin_and_explicit_configuration() {
    let db = db::open_in_memory().await;
    let admin = login(&db, "alice", true).await;
    let viewer = login(&db, "bob", false).await;
    let app = routes(db, None, None);
    assert_eq!(call(&app, POST, "none", None).await.status(), 401);
    assert_eq!(call(&app, POST, &viewer, None).await.status(), 403);
    assert_eq!(call(&app, POST, &admin, None).await.status(), 409);
    let limited = app.layer(Extension(VideoLimit(Some(1))));
    assert_eq!(call(&limited, POST, &admin, None).await.status(), 403);
}

type Fixture = (
    Router,
    deluge::testing::Shared,
    seedbox::testing::Running,
    String,
    Arc<Pipeline>,
);

async fn setup(root: &std::path::Path, pool: &SqlitePool) -> Fixture {
    setup_with(seedbox::testing::start(root).await, pool).await
}

async fn setup_with(server: seedbox::testing::Running, pool: &SqlitePool) -> Fixture {
    let (url, fake) = deluge::testing::start().await;
    let mut deluge = deluge::Client::new(&url, Secret::for_tests("pw")).unwrap();
    assert!(!deluge.previews);
    deluge.previews = true;
    let p = Arc::new(Pipeline {
        deluge,
        fetcher: downloads::Fetcher::new().unwrap(),
        seedbox: Some(seedbox::Seedbox::new(crate::config::Seedbox {
            host: "127.0.0.1".into(),
            port: server.port,
            user: "user".into(),
            password: Secret::for_tests("pw"),
            host_key: server.fingerprint.clone(),
            deluge_dir: "/downloads".into(),
            sftp_dir: "/Completed".into(),
        })),
    });
    let hash = "1".repeat(40);
    sqlx::query("INSERT INTO wanted_movies(id,tmdb_id,title,monitored,source,added_at) VALUES (1,1,'Test',1,'radarr',0)").execute(pool).await.unwrap();
    sqlx::query("INSERT INTO downloads(id,infohash,title,wanted_movie_id,decision,state,added_at,updated_at) VALUES(1,?,'Test',1,'{}','completed',0,0)").bind(&hash).execute(pool).await.unwrap();
    fake.lock().unwrap().torrents.insert(hash.clone(),json!({
        "state":"Seeding","save_path":"/downloads","is_finished":true,
        "file_progress":[1.0,1.0,0.9,1.0,1.0],"file_priorities":[1,0,1,1,1],
        "files":[{"index":3,"path":"../foreign.mp4","size":6},{"index":4,"path":"file.nfo","size":7},
        {"index":0,"path":"hidden/clip.mp4","size":7},{"index":1,"path":"skipped.mp4","size":7},{"index":2,"path":"partial.mp4","size":7}]
    }));
    (
        routes(pool.clone(), Some(p.clone()), None),
        fake,
        server,
        hash,
        p,
    )
}

#[tokio::test]
async fn completed_sftp_seeks_send_an_early_prefix_and_keep_short_ranges_whole() {
    use crate::media_source::MAX_READ;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    let data: Vec<_> = (0..MAX_READ * 3).map(|i| (i % 251) as u8).collect();
    std::fs::write(base.join("clip.mp4"), &data).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][2]["size"] = json!(data.len());
    let admin = login(&pool, "alice", true).await;
    let list = call(&app, POST, &admin, None).await;
    let items: serde_json::Value = serde_json::from_slice(&bytes(list).await).unwrap();
    let id = items["items"][0]["id"].as_str().unwrap();
    let path = format!("/api/v1/watch/{id}");

    // Check the first SFTP request itself. A small HTTP prefix alone
    // cannot return early if the client waits for a larger SFTP reply.
    for (start, length, first) in [
        (0, data.len(), 64 * 1024),
        (19, MAX_READ + 1, 64 * 1024),
        (71, MAX_READ, MAX_READ),
    ] {
        use std::sync::atomic::Ordering;
        server.first_read.store(0, Ordering::Relaxed);
        let end = start + length;
        let range = format!("bytes={start}-{}", end - 1);
        let response = call(&app, &path, &admin, Some(&range)).await;
        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            length.to_string()
        );
        let mut body = response.into_body();
        let prefix = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(prefix.len(), first);
        let requested = server.first_read.load(Ordering::Relaxed);
        if length > MAX_READ {
            assert_eq!(requested, 64 * 1024);
        } else {
            assert!(requested > 64 * 1024);
        }
        assert!(prefix.as_ref() == &data[start..start + first]);
        let rest = body.collect().await.unwrap().to_bytes();
        assert!(rest.as_ref() == &data[start + first..end]);
    }
}

#[tokio::test]
async fn the_session_and_selected_download_are_checked_again_on_every_seek() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("clip.mp4"), b"example").unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let other = login(&pool, "charlie", true).await;
    let r = call(&app, POST, &admin, None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[header::CACHE_CONTROL], "private, no-store");
    let data: serde_json::Value = serde_json::from_slice(&bytes(r).await).unwrap();
    let id = data["items"][0]["id"].as_str().unwrap();
    assert!(id.starts_with("grab.") && id.len() == 37);
    assert_eq!(
        data,
        json!({"hls":false,"items":[{"id":id,"title":"clip.mp4","mime":"video/mp4"}]})
    );
    let path = format!("/api/v1/watch/{id}");
    let denied = call(&app, &path, &other, None).await;
    assert_eq!(denied.status(), 404);
    assert_eq!(denied.headers()[header::CACHE_CONTROL], "private, no-store");
    assert!(server.passwords.lock().unwrap().is_empty());
    let r = call(&app, &path, &admin, Some("bytes=3-5")).await;
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(r.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(bytes(r).await, b"mpl");
    for (field, value) in [
        ("save_path", json!("/downloads2")),
        (
            "save_path",
            json!("/downloads/melete-watch-0123456789abcdef0123456789abcdef"),
        ),
        ("state", json!("Checking")),
        ("file_progress", json!([0.9])),
        ("file_priorities", json!([0])),
    ] {
        let old = std::mem::replace(
            &mut fake.lock().unwrap().torrents.get_mut(&hash).unwrap()[field],
            value,
        );
        assert_eq!(call(&app, &path, &admin, None).await.status(), 404);
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()[field] = old;
    }
    sqlx::query("UPDATE downloads SET state='imported' WHERE id=1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(call(&app, &path, &admin, None).await.status(), 404);
    // Only the one successful range was allowed to authenticate.
    assert_eq!(server.passwords.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_sftp_symlink_or_a_changed_file_length_fails_without_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let base = root.join("hidden");
    std::os::unix::fs::symlink(dir.path(), &base).unwrap();
    std::fs::write(dir.path().join("clip.mp4"), b"example").unwrap();
    let pool = db::open_in_memory().await;
    let (app, _fake, _server, _hash, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let data: serde_json::Value =
        serde_json::from_slice(&bytes(call(&app, POST, &admin, None).await).await).unwrap();
    let path = format!("/api/v1/watch/{}", data["items"][0]["id"].as_str().unwrap());
    let r = call(&app, &path, &admin, None).await;
    assert_eq!(r.status(), 502);
    assert!(
        !String::from_utf8(bytes(r).await)
            .unwrap()
            .contains("hidden")
    );
    std::fs::remove_file(&base).unwrap();
    std::fs::create_dir(&base).unwrap();
    std::fs::write(base.join("clip.mp4"), b"short").unwrap();
    assert_eq!(call(&app, &path, &admin, None).await.status(), 502);
    std::fs::write(base.join("clip.mp4"), b"example").unwrap();
    let r = call(&app, &path, &admin, None).await;
    assert_eq!(r.status(), 200);
    sqlx::query("DELETE FROM tokens")
        .execute(&pool)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1050)).await;
    assert!(r.into_body().collect().await.is_err());
}

#[tokio::test]
async fn listing_offers_a_preview_only_on_eligible_rows_and_connections() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _hash, pipeline) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    async fn first(app: &Router, key: &str) -> serde_json::Value {
        let result = call(app, "/api/v1/downloads", key, None).await;
        assert_eq!(result.status(), 200);
        let list: Vec<serde_json::Value> = serde_json::from_slice(&bytes(result).await).unwrap();
        list[0].clone()
    }
    fake.lock().unwrap().torrents.clear();
    let mut row = first(&app, &admin).await;
    assert_eq!(row["id"], 1);
    assert_eq!(row["preview"], true);
    row["preview"] = json!(false);
    let limited = app.clone().layer(Extension(VideoLimit(Some(1))));
    assert_eq!(first(&limited, &admin).await, row);
    assert_eq!(first(&routes(pool.clone(), None, None), &admin).await, row);
    sqlx::query("UPDATE downloads SET state='downloading' WHERE id=1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(first(&app, &admin).await["preview"], false);
    let torrent = b"d4:infod6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:abcdefghijklmnopqrstee";
    let hash = deluge::torrent_hash(torrent).unwrap();
    pipeline.deluge.recent.remember(1, &hash, torrent);
    assert_eq!(first(&app, &admin).await["preview"], false);
    sqlx::query("UPDATE downloads SET infohash=? WHERE id=1")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    // The fake has no torrent status. A listing can still offer a check.
    let mut active = first(&app, &admin).await;
    assert_eq!(active["preview"], true);
    assert!(!active.to_string().contains("clip.mp4"));
    active["preview"] = json!(false);
    assert_eq!(first(&limited, &admin).await, active);
    for id in 2..=5 {
        pipeline.deluge.recent.remember(id, &hash, torrent);
    }
    assert_eq!(first(&app, &admin).await, active);
}

#[tokio::test]
async fn every_active_seek_checks_the_entire_piece_even_after_completion() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed");
    std::fs::create_dir(&base).unwrap();
    let file = base.join("clip.mp4");
    std::fs::write(&file, b"examp").unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, pipeline) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let mut torrent =
        b"d4:infod6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:".to_vec();
    torrent.extend_from_slice(&sha1::Sha1::digest(b"example"));
    torrent.extend_from_slice(b"ee");
    let hash = deluge::torrent_hash(&torrent).unwrap();
    sqlx::query("UPDATE downloads SET state='downloading',infohash=? WHERE id=1")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    fake.lock().unwrap().torrents.insert(
        hash.clone(),
        json!({
            "state":"Downloading", "save_path":"/downloads", "is_finished":false,
            "file_progress":[0.5], "file_priorities":[1],
            "files":[{"index":0,"path":"clip.mp4","size":7}]
        }),
    );
    pipeline.deluge.recent.remember(2, &hash, &torrent);
    assert_eq!(call(&app, POST, &admin, None).await.status(), 404);
    pipeline.deluge.recent.remember(1, &hash, &torrent);
    let data: serde_json::Value =
        serde_json::from_slice(&bytes(call(&app, POST, &admin, None).await).await).unwrap();
    let path = format!("/api/v1/watch/{}", data["items"][0]["id"].as_str().unwrap());
    let seek = || call(&app, &path, &admin, Some("bytes=0-1"));
    for pending in [b"examp".as_slice(), b"examp\0\0", b"exampl!"] {
        std::fs::write(&file, pending).unwrap();
        let r = seek().await;
        assert_eq!(r.status(), 503);
        assert_eq!(r.headers()[header::RETRY_AFTER], "2");
        assert!(bytes(r).await.is_empty());
    }
    std::fs::write(&file, b"example").unwrap();
    let r = seek().await;
    assert_eq!(r.status(), 206);
    assert_eq!(bytes(r).await, b"ex");
    for (field, value) in [
        ("files", json!([{"index":0,"path":"other.mp4","size":7}])),
        ("files", json!([{"index":0,"path":"clip.mp4","size":8}])),
        ("state", json!("Checking")),
        ("file_priorities", json!([0])),
    ] {
        let old = std::mem::replace(
            &mut fake.lock().unwrap().torrents.get_mut(&hash).unwrap()[field],
            value,
        );
        assert_eq!(seek().await.status(), 404);
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()[field] = old;
    }
    sqlx::query("UPDATE downloads SET state='completed' WHERE id=1")
        .execute(&pool)
        .await
        .unwrap();
    {
        let mut fake = fake.lock().unwrap();
        let row = fake.torrents.get_mut(&hash).unwrap();
        row["state"] = json!("Seeding");
        row["is_finished"] = json!(true);
        row["file_progress"] = json!([1.0]);
    }
    std::fs::write(&file, b"exampl!").unwrap();
    assert_eq!(seek().await.status(), 503);
    for id in 2..=5 {
        pipeline.deluge.recent.remember(id, &hash, &torrent);
    }
    assert_eq!(seek().await.status(), 404);
}

#[tokio::test]
async fn only_the_authorized_response_keeps_its_file_choice_active() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("clip.mp4"), b"example").unwrap();
    let pool = db::open_in_memory().await;
    let (_, _fake, _server, _, pipeline) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    let watch = Arc::new(Shelf::default());
    let app = Router::new()
        .route("/api/v1/downloads/{id}/preview", post(prepare))
        .route("/api/v1/watch/{id}", get(play))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(DownloadState {
            watch: watch.clone(),
            pool: pool.clone(),
            pipeline: Some(pipeline),
            slskd: None,
        });
    let r = call(&app, POST, &admin, None).await;
    let data: serde_json::Value = serde_json::from_slice(&bytes(r).await).unwrap();
    let path = format!("/api/v1/watch/{}", data["items"][0]["id"].as_str().unwrap());
    let activity = watch
        .entries
        .lock()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .activity
        .clone();
    let r = call(&app, &path, &admin, Some("bytes=1-3")).await;
    let before = activity.latest();
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(bytes(r).await, b"xam");
    assert!(activity.latest() > before);
    let r = call(&app, &path, &admin, None).await;
    assert_eq!(r.status(), 200);
    let last = activity.latest();
    sqlx::query("DELETE FROM tokens")
        .execute(&pool)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1050)).await;
    assert!(r.into_body().collect().await.is_err());
    assert_eq!(activity.latest(), last);
}

#[tokio::test]
async fn shared_pieces_require_their_neighbors_but_serve_only_the_selected_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed/set");
    std::fs::create_dir_all(root.join("episodes")).unwrap();
    let video: Vec<u8> = (0..32768).map(|n| n as u8).collect();
    std::fs::write(root.join("intro"), b"abc").unwrap();
    std::fs::write(root.join("episodes/clip.mp4"), &video).unwrap();
    std::fs::write(root.join("extra"), b"notes").unwrap();

    let mut torrent = concat!(
        "d4:infod5:filesl",
        "d6:lengthi3e4:pathl5:introee",
        "d6:lengthi32768e4:pathl8:episodes8:clip.mp4ee",
        "d4:attr1:p6:lengthi2e4:pathl7:pad.mp4ee",
        "d6:lengthi5e4:pathl5:extraee",
        "e4:name3:set12:piece lengthi16384e6:pieces60:"
    )
    .as_bytes()
    .to_vec();
    for piece in [b"abc".as_slice(), &video, b"\0\0notes"]
        .concat()
        .chunks(16384)
    {
        torrent.extend_from_slice(&sha1::Sha1::digest(piece));
    }
    torrent.extend_from_slice(b"ee");
    let hash = deluge::torrent_hash(&torrent).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, pipeline) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    sqlx::query("UPDATE downloads SET state='downloading',infohash=? WHERE id=1")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    pipeline.deluge.recent.remember(1, &hash, &torrent);
    fake.lock().unwrap().torrents.insert(
        hash.clone(),
        json!({
            "state":"Downloading", "save_path":"/downloads", "is_finished":false,
            "file_progress":[1.0,0.9,0.0,1.0], "file_priorities":[1,1,1,1],
            "files":[
                {"index":3,"path":"set/extra","size":5},
                {"index":1,"path":"set/episodes/clip.mp4","size":32768},
                {"index":0,"path":"set/intro","size":3},
                {"index":2,"path":"set/pad.mp4","size":2}
            ]
        }),
    );
    let data: serde_json::Value =
        serde_json::from_slice(&bytes(call(&app, POST, &admin, None).await).await).unwrap();
    let id = data["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        data,
        json!({"hls":false,"items":[{"id":id,"title":"clip.mp4","mime":"video/mp4"}]})
    );
    let path = format!("/api/v1/watch/{id}");
    let full = call(&app, &path, &admin, None).await;
    assert_eq!(full.status(), 200);
    assert_eq!(bytes(full).await, video);
    let tail = || call(&app, &path, &admin, Some("bytes=-2"));
    let response = tail().await;
    assert_eq!(
        response.headers()[header::CONTENT_RANGE],
        "bytes 32766-32767/32768"
    );
    assert_eq!(bytes(response).await, video[32766..]);
    std::fs::write(root.join("extra"), b"wrong").unwrap();
    let response = tail().await;
    assert_eq!(response.status(), 503);
    assert!(bytes(response).await.is_empty());
    std::fs::write(root.join("extra"), b"notes").unwrap();
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["file_priorities"][3] = json!(0);
    assert_eq!(tail().await.status(), 503);
    let middle = call(&app, &path, &admin, Some("bytes=17000-17002")).await;
    assert_eq!(bytes(middle).await, video[17000..17003]);
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["file_priorities"][3] = json!(1);
    std::fs::rename(root.join("extra"), root.join("private")).unwrap();
    std::os::unix::fs::symlink(root.join("private"), root.join("extra")).unwrap();
    let response = tail().await;
    assert_eq!(response.status(), 502);
    assert!(bytes(response).await.is_empty());
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][0]["path"] =
        json!("set/private");
    assert_eq!(tail().await.status(), 404);
}

#[tokio::test]
async fn a_linked_download_folder_plays_but_a_link_inside_a_download_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let disk = dir.path().join("disk");
    std::fs::create_dir_all(disk.join("hidden")).unwrap();
    std::os::unix::fs::symlink(&disk, dir.path().join("Completed")).unwrap();
    let clip = disk.join("hidden/clip.mp4");
    std::fs::write(&clip, b"example").unwrap();
    let pool = db::open_in_memory().await;
    let (app, _fake, _server, _hash, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let data: serde_json::Value =
        serde_json::from_slice(&bytes(call(&app, POST, &admin, None).await).await).unwrap();
    let path = format!("/api/v1/watch/{}", data["items"][0]["id"].as_str().unwrap());
    let r = call(&app, &path, &admin, None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(bytes(r).await, b"example");
    std::fs::rename(&clip, disk.join("elsewhere.mp4")).unwrap();
    std::os::unix::fs::symlink(disk.join("elsewhere.mp4"), &clip).unwrap();
    assert_eq!(call(&app, &path, &admin, None).await.status(), 502);
}

mod settings_saved;
mod watch_only;

#[cfg(feature = "pieria")]
#[tokio::test]
#[ignore = "needs MELETE_PIERIA_PREVIEW and FFmpeg"]
async fn convert_private_remote_segments_in_reverse_order() {
    assert!(std::env::var_os("MELETE_PIERIA_PREVIEW").is_some());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    let file = base.join("clip.mp4");
    assert!(
        std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=r=48000",
                "-t",
                "12",
                "-c:v",
                "libx264",
                "-g",
                "48",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart"
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success()
    );
    // Stopping a cut may cancel a pool acquisition. A single in-memory
    // connection would lose the schema if dropped. Keep the test database
    // outside the SFTP root and use the same pool as the server.
    let data = tempfile::tempdir().unwrap();
    let pool = db::open(data.path()).await.unwrap();
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][2]["size"] =
        json!(file.metadata().unwrap().len());
    let owner = login(&pool, "alice", true).await;
    let other = login(&pool, "other", true).await;
    let list = call(&app, POST, &owner, None).await;
    let items: serde_json::Value = serde_json::from_slice(&bytes(list).await).unwrap();
    let path = format!(
        "/api/v1/watch/{}?convert=",
        items["items"][0]["id"].as_str().unwrap()
    );
    let main = format!("{path}main");
    assert_eq!(call(&app, &main, &other, None).await.status(), 404);
    assert_eq!(
        call(&app, &main, &owner, Some("bytes=0-1")).await.status(),
        404
    );
    let playlist = call(&app, &main, &owner, None).await;
    assert_eq!(playlist.status(), 200);
    let text = String::from_utf8(bytes(playlist).await).unwrap();
    assert_eq!(text.matches("#EXTINF:").count(), 3);
    assert!(!text.contains("hidden") && !text.contains("grab."));
    assert_eq!(
        call(&app, &format!("{path}3"), &owner, None).await.status(),
        404
    );
    for n in [2, 0, 1] {
        let response = call(&app, &format!("{path}{n}"), &owner, None).await;
        assert_eq!(response.status(), 200, "segment {n}");
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        let out = dir.path().join("part.ts");
        std::fs::write(&out, bytes(response).await).unwrap();
        let info = crate::probe::probe(FilePath::new("ffprobe"), &out)
            .await
            .unwrap();
        assert_eq!(info.video[0].codec, "h264");
        assert_eq!(info.audio[0].codec, "aac");
        assert!((info.duration_seconds.unwrap() - 4.).abs() < 0.1);
        assert!(
            std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-xerror", "-i"])
                .arg(&out)
                .args(["-f", "null", "-"])
                .status()
                .unwrap()
                .success()
        );
    }
    // Revoke after the helper has requested source bytes.
    use std::sync::atomic::Ordering;
    server.first_read.store(0, Ordering::Relaxed);
    let cut = format!("{path}0");
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(10), async {
            while server.first_read.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        sqlx::query("DELETE FROM tokens")
            .execute(&pool)
            .await
            .unwrap();
    };
    let (refused, ()) = tokio::join!(call(&app, &cut, &owner, None), revoke);
    assert!(!refused.status().is_success());
    assert!(!String::from_utf8_lossy(&bytes(refused).await).contains("hidden"));
    assert_eq!(call(&app, &main, &owner, None).await.status(), 401);
}

#[cfg(feature = "pieria")]
mod quality;

#[tokio::test]
async fn a_checked_preview_follows_a_finished_torrent_to_its_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Completed/films")).unwrap();
    let file = dir.path().join("Completed/clip.mp4");
    std::fs::write(&file, b"example").unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, pipeline) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let mut torrent =
        b"d4:infod6:lengthi7e4:name8:clip.mp412:piece lengthi16384e6:pieces20:".to_vec();
    torrent.extend_from_slice(&sha1::Sha1::digest(b"example"));
    torrent.extend_from_slice(b"ee");
    let hash = deluge::torrent_hash(&torrent).unwrap();
    sqlx::query("UPDATE downloads SET state='downloading',infohash=? WHERE id=1")
        .bind(&hash)
        .execute(&pool)
        .await
        .unwrap();
    let status = |state: &str, folder: &str, done: f64| {
        json!({
            "state":state, "save_path":folder, "is_finished":done == 1.0,
            "file_progress":[done], "file_priorities":[1],
            "files":[{"index":0,"path":"clip.mp4","size":7}]
        })
    };
    let set = |value| fake.lock().unwrap().torrents.insert(hash.clone(), value);
    set(status("Downloading", "/downloads", 0.5));
    pipeline.deluge.recent.remember(1, &hash, &torrent);
    let list = bytes(call(&app, POST, &admin, None).await).await;
    let list: serde_json::Value = serde_json::from_slice(&list).unwrap();
    let path = format!("/api/v1/watch/{}", list["items"][0]["id"].as_str().unwrap());
    let seek = || call(&app, &path, &admin, Some("bytes=0-1"));
    assert_eq!(seek().await.status(), 206);

    std::fs::rename(&file, dir.path().join("Completed/films/clip.mp4")).unwrap();
    set(status("Seeding", "/downloads/films", 1.0));
    let r = seek().await;
    assert_eq!(r.status(), 206);
    assert_eq!(bytes(r).await, b"ex");
    // Never outside the folder Melete may read.
    set(status("Seeding", "/elsewhere", 1.0));
    assert_eq!(seek().await.status(), 404);
}

#[tokio::test]
async fn previews_outlast_other_services_settings_but_not_new_download_settings() {
    let pool = db::open_in_memory().await;
    let settings = |url: &str| crate::config::Downloads {
        download_previews: true,
        deluge_url: url.into(),
        deluge_password: Secret::for_tests("pw"),
        seedbox: None,
    };
    let kept = super::super::Watch::default();
    let build = |settings: &crate::config::Downloads| {
        let mut deluge = deluge::Client::configured(settings).unwrap();
        kept.carry_on(settings, &mut deluge);
        Arc::new(Pipeline {
            deluge,
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        })
    };
    let first = build(&settings("http://127.0.0.1:1"));
    let shelf = kept.shelf(Some(&first));
    let again = build(&settings("http://127.0.0.1:1"));
    assert!(Arc::ptr_eq(&first.deluge.recent, &again.deluge.recent));
    assert!(Arc::ptr_eq(&shelf, &kept.shelf(Some(&again))));
    // Downloads off, or somewhere else: nothing of it is shown.
    assert!(!Arc::ptr_eq(&shelf, &kept.shelf(None)));
    let other = build(&settings("http://127.0.0.1:2"));
    assert!(!Arc::ptr_eq(&first.deluge.recent, &other.deluge.recent));
    assert!(!Arc::ptr_eq(&shelf, &kept.shelf(Some(&other))));
    assert!(!Arc::ptr_eq(&shelf, &kept.shelf(Some(&first))));
    pool.close().await;
}
