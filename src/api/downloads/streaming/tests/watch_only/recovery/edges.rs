use super::*;
use std::time::Duration;

async fn updates(fake: &deluge::testing::Shared, minimum: usize) {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if fake.lock().unwrap().option_updates.len() >= minimum {
                return;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn edge_start_waits_for_both_ends() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (old, fake, _server, _, mut p) = setup(dir.path(), &pool).await;
    drop(old);
    Arc::get_mut(&mut p).unwrap().deluge.edge_start = true;
    let app = routes(pool.clone(), Some(p), None);
    let admin = login(&pool, "alice", true).await;
    let size = 16 * 1024 * 1024;
    let hash = publish_bytes(&pool, 7, "clip.mp4", false, &vec![0; size]).await;
    let mut pieces = vec![0; size / 16384];
    pieces[..64].fill(3);
    fake.lock().unwrap().watch_next = Some(json!({
        "state":"Downloading","is_finished":false,"time_added":500.0,"label":"",
        "files":[{"path":"clip.mp4","size":size,"index":0}],
        "file_progress":[0.25],"file_priorities":[4],"pieces":pieces,
        "move_completed":false,"sequential_download":false,"prioritize_first_last_pieces":true
    }));
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    assert_eq!(ticket["cleanup"], false);
    {
        let state = fake.lock().unwrap();
        let added = &state.added_options[&hash];
        assert_eq!(
            added["sequential_download"], false,
            "expected edge-first addition"
        );
        assert_eq!(added["prioritize_first_last_pieces"], true);
        assert!(state.option_updates.is_empty());
    }
    tokio::time::sleep(Duration::from_secs(6)).await;
    {
        let mut state = fake.lock().unwrap();
        assert!(state.option_updates.is_empty());
        pieces[size / 16384 - 64..].fill(3);
        state.torrents.get_mut(&hash).unwrap()["pieces"] = json!(pieces);
    }
    updates(&fake, 1).await;
    assert_eq!(
        fake.lock().unwrap().option_updates,
        vec![json!([[hash],{"sequential_download":true}])]
    );
}

#[tokio::test]
async fn edge_start_never_adopts_a_changed_torrent_or_daemon() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (old, fake, _server, _, mut p) = setup(dir.path(), &pool).await;
    drop(old);
    let size = 8 * 1024 * 1024;
    let hash = publish_bytes(&pool, 7, "clip.mp4", false, &vec![0; size]).await;
    let (target, bytes) = downloads::prepare_stream(&pool, &p, 7, false)
        .await
        .unwrap()
        .unwrap();
    assert!(p.deluge.prepare_edges(&target).await.is_none());
    let client = &mut Arc::get_mut(&mut p).unwrap().deluge;
    client.edge_start = true;
    client.playhead = true;
    assert!(client.prepare_edges(&target).await.is_none());
    client.playhead = false;
    let mut plan = client.prepare_edges(&target).await.unwrap();
    let row = json!({
        "state":"Downloading","is_finished":false,"time_added":500.0,"label":"",
        "files":[{"path":"clip.mp4","size":size,"index":0}],
        "file_progress":[0.25],"file_priorities":[1],"pieces":vec![0;size/16384],
        "move_completed":false,"sequential_download":false,"prioritize_first_last_pieces":true,
        "save_path":target.folder
    });
    fake.lock().unwrap().watch_next = Some(row.clone());
    client
        .start_stream(&target, &bytes, Some(&plan))
        .await
        .unwrap();
    client
        .poll_edges(&mut plan, &target, false, async { true })
        .await
        .unwrap();
    for (field, value) in [
        ("time_added", json!(501.0)),
        ("save_path", json!("/downloads/unrelated")),
        ("state", json!("Paused")),
        ("state", json!("Checking")),
        ("state", json!("Queued")),
        ("file_priorities", json!([])),
        ("is_finished", json!(true)),
        ("file_priorities", json!([0])),
        ("file_priorities", json!([4])),
        ("file_priorities", json!([7])),
        ("label", json!("other")),
        ("move_completed", json!(true)),
        ("sequential_download", json!(true)),
        ("prioritize_first_last_pieces", json!(false)),
        ("pieces", json!([])),
        ("pieces", json!(vec![7; size / 16384])),
        ("files", json!([{"path":"other.mp4","size":size,"index":0}])),
    ] {
        let mut next = row.clone();
        next[field] = value;
        fake.lock().unwrap().torrents.insert(hash.clone(), next);
        assert!(
            client
                .poll_edges(&mut plan, &target, true, async { true })
                .await
                .is_none()
        );
    }
    fake.lock().unwrap().torrents.insert(hash.clone(), row);
    assert!(
        client
            .poll_edges(&mut plan, &target, true, async { false })
            .await
            .is_none()
    );
    fake.lock().unwrap().hosts = Some(json!([["another", "localhost", 58846, "localclient"]]));
    assert!(
        client
            .poll_edges(&mut plan, &target, true, async { true })
            .await
            .is_none()
    );
    assert!(fake.lock().unwrap().option_updates.is_empty());
    fake.lock().unwrap().hosts = None;
    assert!(
        client
            .poll_edges(&mut plan, &target, true, async { true })
            .await
            .is_none()
    );
    assert_eq!(
        fake.lock().unwrap().option_updates,
        vec![json!([[hash],{"sequential_download":true}])]
    );
}

#[tokio::test]
async fn closing_or_revoking_a_ticket_prevents_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Completed")).unwrap();
    let pool = db::open_in_memory().await;
    let (old, fake, _server, _, mut p) = setup(dir.path(), &pool).await;
    drop(old);
    Arc::get_mut(&mut p).unwrap().deluge.edge_start = true;
    let app = routes(pool.clone(), Some(p), None);
    let admin = login(&pool, "alice", true).await;
    let size = 8 * 1024 * 1024;
    let mut hashes = vec![];
    for id in 7..9 {
        let name = format!("video-{id}.mp4");
        let hash = publish_bytes(&pool, id, &name, false, &vec![0; size]).await;
        fake.lock().unwrap().watch_next = Some(json!({
            "state":"Downloading","is_finished":false,"time_added":500.0,"label":"",
            "files":[{"path":name,"size":size,"index":0}],
            "file_progress":[0.25],"file_priorities":[1],"pieces":vec![0;size/16384],
            "move_completed":false,"sequential_download":false,"prioritize_first_last_pieces":true
        }));
        let path = format!("/api/v1/releases/{id}/stream");
        let ticket = json_response(request(&app, "POST", &path, &admin).await).await;
        assert_eq!(
            fake.lock().unwrap().added_options[&hash]["sequential_download"],
            false
        );
        hashes.push(hash);
        if id == 7 {
            let end = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
            assert_eq!(request(&app, "DELETE", &end, &admin).await.status(), 204);
        }
    }
    sqlx::query("DELETE FROM tokens")
        .execute(&pool)
        .await
        .unwrap();
    for hash in hashes {
        fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["pieces"] =
            json!(vec![3; size / 16384]);
    }
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(fake.lock().unwrap().option_updates.is_empty());
}
