use super::*;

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

#[tokio::test]
async fn a_player_carries_on_after_its_session_is_gone() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        return;
    }
    let mut f = fixture().await;
    let url = playlist_url(&f, json!({"video_codec":"copy","audio_codecs":["aac"]})).await;
    let playlist =
        String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await).unwrap();
    let last = playlist.lines().rfind(|l| l.ends_with(".ts")).unwrap();
    let part = url.replace("main.m3u8", last);
    let before = get_bytes(&f, &part, "video/mp2t").await;
    // Nothing of the session is left, as after a long pause or a restart.
    f.app = routes(
        f.pool.clone(),
        "ffprobe".into(),
        f.transcoder.clone(),
        f._dir.path().join("subtitles"),
    );
    assert_eq!(get_bytes(&f, &part, "video/mp2t").await, before);
}

/// The playlist for 20 seconds of noise at 40 Mbit/s, a keyframe every `gop` frames of 24 a second.
async fn heavy_playlist(f: &Fixture, gop: &str) -> (String, String) {
    let clip = f._dir.path().join("library/clip.mkv");
    let made = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=1280x720:rate=24:duration=20,noise=alls=60:allf=t")
        .args(["-f", "lavfi", "-i", "sine=d=20:r=48000"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", gop])
        .args(["-b:v", "40M", "-minrate", "40M", "-maxrate", "40M"])
        .args(["-bufsize", "40M", "-x264-params", "nal-hrd=cbr"])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&clip)
        .status()
        .await
        .unwrap();
    assert!(made.success());
    let size = std::fs::metadata(&clip).unwrap().len() as i64;
    sqlx::query("UPDATE media_files SET size = ? WHERE id = 1")
        .bind(size)
        .execute(&f.pool)
        .await
        .unwrap();
    let url = playlist_url(f, json!({"video_codec":"copy","audio_codecs":["aac"]})).await;
    let playlist = get_bytes(f, &url, "application/vnd.apple.mpegurl").await;
    (url, String::from_utf8(playlist).unwrap())
}

#[tokio::test]
async fn a_heavy_film_is_cut_small_enough_to_play_to_the_end() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        return;
    }
    let f = fixture().await;
    let (url, playlist) = heavy_playlist(&f, "48").await;
    let parts: Vec<_> = playlist.lines().filter(|l| l.ends_with(".ts")).collect();
    assert!(parts[0].contains('-'), "{playlist}");
    for part in parts {
        get_bytes(&f, &url.replace("main.m3u8", part), "video/mp2t").await;
    }
}

#[tokio::test]
async fn a_heavy_film_with_few_keyframes_is_left_to_ffmpeg() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        return;
    }
    let f = fixture().await;
    let (_, playlist) = heavy_playlist(&f, "240").await;
    assert!(playlist.contains("\n0.ts\n"), "{playlist}");
}
