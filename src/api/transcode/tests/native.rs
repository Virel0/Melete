use super::*;

mod sessions;

#[tokio::test]
async fn remux_uses_the_requested_track_and_requires_the_same_live_link() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        return;
    }
    let f = fixture().await;
    let request = json!({"video_codec":"copy","audio_codecs":["aac"]});
    let url = playlist_url(&f, request.clone()).await;
    let playlist =
        String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await).unwrap();
    assert!(playlist.contains("#EXT-X-DISCONTINUITY"), "{playlist}");
    let parts: Vec<_> = playlist.lines().filter(|l| l.ends_with(".ts")).collect();
    assert_eq!(parts.len(), 2);
    let other = playlist_url(&f, request).await;
    let second =
        String::from_utf8(get_bytes(&f, &other, "application/vnd.apple.mpegurl").await).unwrap();
    let second_part = second.lines().find(|l| l.ends_with("-0.ts")).unwrap();
    assert_eq!(
        call(&f, "GET", &other.replace("main.m3u8", parts[0]), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    for part in parts.iter().rev() {
        let data = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp2t").await;
        let path = f._dir.path().join("part.ts");
        std::fs::write(&path, data).unwrap();
        let info = crate::probe::probe(std::path::Path::new("ffprobe"), &path)
            .await
            .unwrap();
        assert_eq!(info.video[0].codec, "h264");
        assert_eq!(info.audio[0].codec, "aac");
    }
    assert_eq!(f.transcoder.running_count(), 0);
    let changed = playlist_url(&f, json!({"video_codec":"copy","audio_mode":"dialogue"})).await;
    let ordinary =
        String::from_utf8(get_bytes(&f, &changed, "application/vnd.apple.mpegurl").await).unwrap();
    assert!(ordinary.contains("\n0.ts\n"));
    let file = f._dir.path().join("library/clip.mkv");
    let replacement = f._dir.path().join("copy.mkv");
    std::fs::copy(&file, &replacement).unwrap();
    std::fs::rename(replacement, file).unwrap();
    assert_eq!(
        call(&f, "GET", &other.replace("main.m3u8", second_part), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let reopened =
        String::from_utf8(get_bytes(&f, &other, "application/vnd.apple.mpegurl").await).unwrap();
    assert!(reopened.contains("\n0.ts\n"));
    let current = playlist_url(&f, json!({"video_codec":"copy","audio_codecs":["aac"]})).await;
    let playlist =
        String::from_utf8(get_bytes(&f, &current, "application/vnd.apple.mpegurl").await).unwrap();
    let part = playlist.lines().find(|l| l.ends_with("-0.ts")).unwrap();
    sqlx::query("DELETE FROM tokens WHERE id = ?")
        .bind(f.token_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&f, "GET", &current.replace("main.m3u8", part), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}
