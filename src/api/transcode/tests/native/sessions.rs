use super::*;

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

#[tokio::test]
async fn the_dolby_vision_fallback_is_only_for_copied_video() {
    let f = fixture().await;
    let mut settings = json!({"video_codec":"h264","dolby_vision_fallback":"base"});
    assert_eq!(transcode_answer(&f, &settings).await.0, StatusCode::OK);
    settings["video_codec"] = json!("copy");
    let refused = transcode_answer(&f, &settings).await.0;
    assert_eq!(refused, StatusCode::UNPROCESSABLE_ENTITY);
}
