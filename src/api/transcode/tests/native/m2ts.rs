use super::*;

#[tokio::test]
async fn m2ts_window_seeks_and_revocation() {
    window("24", "48", &[]).await;
}

#[tokio::test]
async fn m2ts_fractional_window_seeks_and_revocation() {
    window("24000/1001", "29", &["-pes_payload_size", "128"]).await;
}

async fn window(rate: &str, group: &str, extra: &[&str]) {
    let f = fixture().await;
    let path = f._dir.path().join("library/long.m2ts");
    let ok = tokio::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=320x180:rate={rate}:duration=180"),
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo:d=180",
            "-c:v",
            "libx264",
            "-threads",
            "3",
            "-preset",
            "ultrafast",
            "-g",
            group,
            "-sc_threshold",
            "0",
            "-bf",
            "2",
            "-c:a",
            "aac",
        ])
        .args(extra)
        .args(["-mpegts_m2ts_mode", "1", "-f", "mpegts"])
        .arg(&path)
        .status()
        .await
        .unwrap();
    assert!(ok.success());
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size > 12 * 1024 * 1024);
    sqlx::query("UPDATE media_files SET rel_path='long.m2ts',size=? WHERE id=1")
        .bind(size as i64)
        .execute(&f.pool)
        .await
        .unwrap();
    let request = json!({"video_codec":"copy","audio_codecs":["aac"]});
    let (status, body) = transcode_answer(&f, &request).await;
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        return;
    }
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = body["playlist_url"].as_str().unwrap();
    let text =
        String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
    let parts: Vec<_> = text.lines().filter(|line| line.ends_with(".ts")).collect();
    assert!(parts.len() >= 30);
    for i in [parts.len() - 1, 0, parts.len() / 2] {
        let data = get_bytes(&f, &url.replace("main.m3u8", parts[i]), "video/mp2t").await;
        let cut = f._dir.path().join("cut.ts");
        std::fs::write(&cut, data).unwrap();
        let decoded = tokio::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-xerror", "-i"])
            .arg(cut)
            .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
            .status()
            .await
            .unwrap();
        assert!(decoded.success());
    }
    assert_eq!(f.transcoder.running_count(), 0);
    sqlx::query("DELETE FROM tokens WHERE id = ?")
        .bind(f.token_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&f, "GET", &url.replace("main.m3u8", parts[0]), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn m2ts_hdr_map_and_distant_cuts() {
    hdr_window("stereo", 2).await;
}

#[tokio::test]
async fn m2ts_hdr_preserves_mono() {
    hdr_window("mono", 1).await;
}

#[tokio::test]
async fn m2ts_hdr_preserves_the_requested_three_front_speakers() {
    hdr_window("3.0", 3).await;
}

async fn hdr_window(layout: &str, channels: i64) {
    let f = fixture().await;
    let path = f._dir.path().join("library/hdr.m2ts");
    let status=tokio::process::Command::new("ffmpeg")
        .args(["-nostdin","-v","error","-f","lavfi","-i","testsrc2=size=640x360:rate=24:duration=36",
        "-f","lavfi","-i",&format!("anullsrc=r=48000:cl={layout}:d=36"),
        "-c:v","libx265","-preset","ultrafast","-pix_fmt","yuv420p10le","-b:v","4200k",
        "-x265-params","pools=1:frame-threads=1:keyint=48:min-keyint=48:scenecut=0:open-gop=0:\
        log-level=error:repeat-headers=1:aud=1:colorprim=9:colormatrix=9:transfer=16:max-cll=1000,400",
        "-c:a","aac","-mpegts_m2ts_mode","1","-f","mpegts"])
        .arg(&path).status().await.unwrap();
    assert!(status.success());
    let size = std::fs::metadata(path).unwrap().len();
    assert!(size > 12 * 1024 * 1024);
    sqlx::query("UPDATE media_files SET rel_path='hdr.m2ts',size=? WHERE id=1")
        .bind(size as i64)
        .execute(&f.pool)
        .await
        .unwrap();
    let mut request = json!({"video_codec":"copy","audio_codecs":["aac"]});
    if channels > 2 {
        let (status, _) = transcode_answer(&f, &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        request["audio_channels"] = json!(channels);
    }
    let (status, body) = transcode_answer(&f, &request).await;
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        return;
    }
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = body["playlist_url"].as_str().unwrap();
    let playlist =
        String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
    let map = playlist
        .lines()
        .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
        .unwrap();
    let init = get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4").await;
    let parts: Vec<_> = playlist.lines().filter(|l| l.ends_with(".m4s")).collect();
    assert_eq!(parts.len(), 18);
    for i in [17, 0, 9] {
        let media = get_bytes(&f, &url.replace("main.m3u8", parts[i]), "video/mp4").await;
        let path = f._dir.path().join("cut.mp4");
        std::fs::write(&path, [init.as_slice(), media.as_slice()].concat()).unwrap();
        let info = crate::probe::probe(std::path::Path::new("ffprobe"), &path)
            .await
            .unwrap();
        assert_eq!(info.video[0].hdr.as_deref(), Some("HDR10"));
        assert_eq!(info.audio[0].codec, "aac");
        assert_eq!(info.audio[0].channels, Some(channels));
        assert_eq!(info.audio[0].channel_layout.as_deref(), Some(layout));
        assert!(
            tokio::process::Command::new("ffmpeg")
                .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                .arg(&path)
                .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
                .status()
                .await
                .unwrap()
                .success()
        );
    }
    assert_eq!(f.transcoder.running_count(), 0);
    sqlx::query("DELETE FROM tokens WHERE id = ?")
        .bind(f.token_id)
        .execute(&f.pool)
        .await
        .unwrap();
    for part in [map, parts[0]] {
        assert_eq!(
            call(&f, "GET", &url.replace("main.m3u8", part), None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }
}
