use super::*;

pub(super) fn single(data: &[u8], name: &str, width: usize) -> Vec<u8> {
    let mut torrent = format!(
        "d4:infod6:lengthi{}e4:name{}:{name}12:piece lengthi{width}e6:pieces{}:",
        data.len(),
        name.len(),
        data.len().div_ceil(width) * 20
    )
    .into_bytes();
    for piece in data.chunks(width) {
        torrent.extend_from_slice(&sha1::Sha1::digest(piece));
    }
    torrent.extend_from_slice(b"ee");
    torrent
}

#[tokio::test]
async fn unequal_piece_sizes_verify_the_donor_and_the_original_even_on_a_tiny_seek() {
    for (a, b) in [(PIECE, 4 * PIECE), (4 * PIECE, PIECE)] {
        play(a, b, false).await;
        play(a, b, true).await;
    }
}

async fn play(a: usize, b: usize, different_cut: bool) {
    let data: Vec<_> = (0..8 * PIECE + 13).map(|i| (i % 251) as u8).collect();
    let mut copy = data.clone();
    if different_cut {
        copy[1] ^= 1;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, _server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let h = publish_torrent(&pool, 7, single(&data, "clip.mp4", a), false).await;
    let other = publish_torrent(&pool, 8, single(&copy, "copy.mp4", b), false).await;
    sqlx::query("INSERT INTO indexers(id,name,url,api_key,enabled,categories,movie_search_params,
            tv_search_params,source,added_at,tracker,proxy)
         SELECT id,'Feed' || id,download_url,'',1,'[]','[]','[]','melete',0,'public',0 FROM release_decisions;
         UPDATE release_decisions SET indexer_id=id;")
        .execute(&pool).await.unwrap();
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    json_response(request(&app, "POST", "/api/v1/releases/8/stream", &admin).await).await;
    let target = place(&root, &fake, &h, "clip.mp4");
    let backup = place(&root, &fake, &other, "copy.mp4");
    std::fs::write(target, vec![0; data.len()]).unwrap();
    std::fs::write(&backup, &copy).unwrap();
    for row in fake.lock().unwrap().torrents.values_mut() {
        row["files"][0]["size"] = json!(data.len());
    }
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let read = |range: &'static str| call(&app, &watch, &admin, Some(range));
    let tiny = || read("bytes=3-3");
    if different_cut {
        assert_eq!(tiny().await.status(), 503);
        return;
    }
    assert_eq!(bytes(tiny().await).await, data[3..4]);
    assert_eq!(bytes(read("bytes=-7").await).await, data[data.len() - 7..]);
    // A change outside the requested range still invalidates the read.
    copy[4 * PIECE - 1] ^= 1;
    std::fs::write(&backup, copy).unwrap();
    assert_eq!(tiny().await.status(), 503);
    std::fs::write(&backup, data).unwrap();
    sqlx::query("UPDATE indexers SET tracker='private' WHERE id=8")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(tiny().await.status(), 503);
    assert_eq!(fake.lock().unwrap().added_options.len(), 2);
    assert!(fake.lock().unwrap().data_removed.is_empty());
}
