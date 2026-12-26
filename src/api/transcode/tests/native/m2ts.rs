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
