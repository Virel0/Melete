use super::*;
use std::process::Command;

fn generate(path: &FilePath) {
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=12",
                "-f",
                "lavfi",
                "-i",
                "sine=r=48000",
                "-t",
                "12",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-g",
                "24",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart"
            ])
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}

async fn check_cut(response: Response, file: &FilePath, width: i64, height: i64) {
    assert_eq!(response.status(), 200, "conversion at {height} lines");
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let data = bytes(response).await;
    assert!(data.len() <= 12 * 1024 * 1024);
    std::fs::write(file, data).unwrap();
    let info = crate::probe::probe(FilePath::new("ffprobe"), file)
        .await
        .unwrap();
    let video = &info.video[0];
    assert_eq!(video.codec, "h264");
    assert_eq!((video.width, video.height), (Some(width), Some(height)));
    assert_eq!(info.audio[0].codec, "aac");
    assert!((info.duration_seconds.unwrap() - 4.).abs() < 0.1);
    assert!(
        Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-xerror", "-i"])
            .arg(file)
            .args(["-f", "null", "-"])
            .status()
            .unwrap()
            .success()
    );
}

#[tokio::test]
#[ignore = "needs MELETE_PIERIA_PREVIEW, MELETE_PIERIA_PREVIEW_HEIGHT=1080 and FFmpeg"]
async fn convert_private_remote_segments_at_selected_sizes() {
    assert_eq!(
        std::env::var("MELETE_PIERIA_PREVIEW_HEIGHT").as_deref(),
        Ok("1080")
    );
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("Completed/hidden");
    std::fs::create_dir_all(&base).unwrap();
    let file = base.join("clip.mp4");
    generate(&file);
    // Stopping a cut may cancel a pool acquisition. A single in-memory
    // connection would lose the schema if dropped. Keep the test database
    // outside the SFTP root and use the same pool as the server.
    let data = tempfile::tempdir().unwrap();
    let pool = db::open(data.path()).await.unwrap();
    assert!(file.metadata().unwrap().len() > crate::media_source::MAX_READ as u64);
    let (app, fake, server, hash, _) = setup(dir.path(), &pool).await;
    fake.lock().unwrap().torrents.get_mut(&hash).unwrap()["files"][2]["size"] =
        json!(file.metadata().unwrap().len());
    let owner = login(&pool, "alice", true).await;
    let other = login(&pool, "other", true).await;
    let list = call(&app, POST, &owner, None).await;
    let items: serde_json::Value = serde_json::from_slice(&bytes(list).await).unwrap();
    assert_eq!(items["hls_max_height"], 1080);
    let url = format!(
        "/api/v1/watch/{}",
        items["items"][0]["id"].as_str().unwrap()
    );
    for q in [
        "?convert=0&batch=1",
        "?convert=main&height=2160",
        "?convert=0&height=720&height=360",
        "?height=1080",
    ] {
        assert_eq!(
            call(&app, &format!("{url}{q}"), &owner, None)
                .await
                .status(),
            404
        );
    }
    for (height, width, query) in [
        (360, 640, ""),
        (720, 1280, "&height=720"),
        (1080, 1920, "&height=1080"),
    ] {
        let main = format!("{url}?convert=main{query}");
        assert_eq!(call(&app, &main, &other, None).await.status(), 404);
        let playlist = call(&app, &main, &owner, None).await;
        use std::sync::atomic::Ordering;
        assert_eq!(playlist.status(), 200);
        assert_eq!(server.first_read.load(Ordering::Relaxed), 64 * 1024);
        let text = String::from_utf8(bytes(playlist).await).unwrap();
        let segments: Vec<_> = text.lines().filter(|s| !s.starts_with('#')).collect();
        assert_eq!(segments.len(), 3);
        for n in [2, 0, 1] {
            assert_eq!(segments[n], format!("?convert={n}{query}"));
            let cut = format!("{url}{}", segments[n]);
            assert_eq!(call(&app, &cut, &other, None).await.status(), 404);
            let response = call(&app, &cut, &owner, None).await;
            let grouped = std::env::var("MELETE_PIERIA_PREVIEW_BATCH").as_deref() == Ok("1");
            let expected = if grouped { 128 * 1024 } else { 64 * 1024 };
            assert_eq!(server.first_read.load(Ordering::Relaxed), expected);
            check_cut(
                response,
                &dir.path().join(format!("cut-{height}-{n}.ts")),
                width,
                height,
            )
            .await;
        }
    }
}
