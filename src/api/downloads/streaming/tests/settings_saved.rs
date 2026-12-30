//! What becomes of a watched release when the API is set up afresh for new settings.
use super::watch_only::{LIST, START, json_response, release, request, seeded};
use super::*;

#[tokio::test]
async fn cleanup_still_happens_after_another_services_settings_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let server = seedbox::testing::start(dir.path()).await;
    let (url, fake) = deluge::testing::start().await;
    let settings = crate::config::Downloads {
        download_previews: true,
        deluge_url: url,
        deluge_password: Secret::for_tests("pw"),
        seedbox: Some(crate::config::Seedbox {
            host: "127.0.0.1".into(),
            port: server.port,
            user: "user".into(),
            password: Secret::for_tests("pw"),
            host_key: server.fingerprint.clone(),
            deluge_dir: "/downloads".into(),
            sftp_dir: "/Completed".into(),
        }),
    };
    let kept = crate::api::downloads::Watch::default();
    let build = || {
        let mut deluge = deluge::Client::configured(&settings).unwrap();
        kept.carry_on(&settings, &mut deluge);
        let pipeline = Arc::new(Pipeline {
            deluge,
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: settings.seedbox.clone().map(seedbox::Seedbox::new),
        });
        crate::api::downloads::routes_with(pool.clone(), Some(pipeline), None, &kept)
    };
    sqlx::query(
        "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at)
             VALUES (1, 1, 'Test', 1, 'radarr', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let hash = release(&pool, false).await;
    let admin = login(&pool, "alice", true).await;
    fake.lock().unwrap().watch_next = Some(seeded());

    let before = build();
    let start = format!("{START}?cleanup=true");
    let ticket = json_response(request(&before, "POST", &start, &admin).await).await;
    assert_eq!(ticket["cleanup"], true);
    let folder = fake.lock().unwrap().torrents[&hash]["save_path"].clone();
    let folder = folder.as_str().unwrap().strip_prefix("/downloads/");
    let folder = dir.path().join("Completed").join(folder.unwrap());
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("clip.mp4"), b"example").unwrap();
    let after = build();
    drop(before);
    let listed = json_response(call(&after, LIST, &admin, None).await).await;
    assert_eq!(listed["items"][0]["id"], ticket["id"]);
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    assert_eq!(request(&after, "DELETE", &path, &admin).await.status(), 204);
    tokio::time::timeout(Duration::from_secs(10), async {
        while fake.lock().unwrap().data_removed.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fake.lock().unwrap().data_removed, [hash]);
}

#[tokio::test]
async fn turning_downloads_off_forgets_what_was_watched() {
    let settings = crate::config::Downloads {
        download_previews: true,
        deluge_url: "http://127.0.0.1:1".into(),
        deluge_password: Secret::for_tests("pw"),
        seedbox: None,
    };
    let kept = crate::api::downloads::Watch::default();
    let build = || {
        let mut deluge = deluge::Client::configured(&settings).unwrap();
        kept.carry_on(&settings, &mut deluge);
        Arc::new(Pipeline {
            deluge,
            fetcher: downloads::Fetcher::new().unwrap(),
            seedbox: None,
        })
    };
    let shelf = Arc::downgrade(&kept.shelf(Some(&build())));
    assert!(
        shelf.upgrade().is_some(),
        "kept with nobody else holding it"
    );
    kept.clear();
    assert!(shelf.upgrade().is_none());
    build();
    assert!(shelf.upgrade().is_none(), "turned on again, it starts over");
}
