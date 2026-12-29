use super::*;

#[tokio::test]
async fn switch_to_a_finished_copy_across_seeks_only_when_every_piece_matches() {
    switch(true).await;
    switch(false).await;
}

async fn switch(identical: bool) {
    let data: Vec<_> = (0..PIECE * 6 + 7).map(|n| (n % 251) as u8).collect();
    let mut copy = data.clone();
    if !identical {
        *copy.last_mut().unwrap() ^= 1;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let hash = publish_bytes(&pool, 7, "clip.mp4", false, &data).await;
    let donor = publish_bytes(&pool, 8, "copy.mp4", false, &copy).await;
    sqlx::query("INSERT INTO indexers(id,name,url,api_key,enabled,categories,movie_search_params,
            tv_search_params,source,added_at,tracker,proxy)
         SELECT id,'Feed' || id,download_url,'',1,'[]','[]','[]','melete',0,'public',0 FROM release_decisions;
         UPDATE release_decisions SET indexer_id=id;")
        .execute(&pool).await.unwrap();
    let mut paths = vec![];
    for id in [7, 8] {
        let start = format!("/api/v1/releases/{id}/stream");
        let t = json_response(request(&app, "POST", &start, &admin).await).await;
        paths.push(format!("{LIST}/{}", t["id"].as_str().unwrap()));
    }
    let target = place(&root, &fake, &hash, "clip.mp4");
    let backup = place(&root, &fake, &donor, "copy.mp4");
    let mut partial = data.clone();
    partial[0] ^= 1;
    std::fs::write(&target, &partial).unwrap();
    std::fs::write(&backup, &copy).unwrap();
    {
        let mut f = fake.lock().unwrap();
        for row in f.torrents.values_mut() {
            row["files"][0]["size"] = json!(data.len());
        }
        let row = f.torrents.get_mut(&donor).unwrap();
        row["state"] = json!("Seeding");
        row["is_finished"] = json!(true);
        row["file_progress"] = json!([1.0]);
    }
    let files = json_response(call(&app, &paths[0], &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let read = |range: &'static str| call(&app, &watch, &admin, Some(range));
    let calls = || {
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| *c == "core.get_torrents_status")
            .count()
    };
    let seek = || read("bytes=32768-98303");
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    let primary_only = calls() - before;
    assert_eq!(primary_only, 1);
    // A genuine hole permits repair even if the final piece differs.
    let repair = || read("bytes=0-6");
    assert_eq!(bytes(repair().await).await, data[..7]);
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    // Only an exact copy merits the two additional status checks.
    assert_eq!(calls() - before, if identical { 3 } else { primary_only });
    if !identical {
        return;
    }
    let mut bad = data.clone();
    bad[5 * PIECE] ^= 1;
    std::fs::write(&backup, bad).unwrap();
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    assert_eq!(calls() - before, 3);
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    assert_eq!(calls() - before, primary_only);
    std::fs::write(&backup, &data).unwrap();
    assert_eq!(bytes(repair().await).await, data[..7]);
    sqlx::query("UPDATE indexers SET tracker='private' WHERE id=8")
        .execute(&pool)
        .await
        .unwrap();
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    assert_eq!(calls() - before, 2);
    sqlx::query("UPDATE indexers SET tracker='public'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(bytes(repair().await).await, data[..7]);
    assert_eq!(
        request(&app, "DELETE", &paths[1], &admin).await.status(),
        204
    );
    let before = calls();
    assert_eq!(bytes(seek().await).await, data[2 * PIECE..6 * PIECE]);
    assert_eq!(calls() - before, primary_only);
    assert_eq!(repair().await.status(), 503);
    assert_eq!(std::fs::read(target).unwrap(), partial);
    assert_eq!(fake.lock().unwrap().added_options.len(), 2);
    assert!(fake.lock().unwrap().data_removed.is_empty());
}
