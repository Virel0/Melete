use super::*;

#[tokio::test]
#[ignore = "requires a short single-track dual-layer Profile 7 MP4"]
async fn dual_layer_profile_7_is_opt_in_and_native_only() {
    let f = fixture().await;
    let path = f._dir.path().join("library/dual.mp4");
    let size = std::fs::copy(std::env::var_os("MELETE_TEST_PROFILE_7").unwrap(), &path).unwrap();
    sqlx::query("UPDATE media_files SET rel_path='dual.mp4',size=? WHERE id=1")
        .bind(i64::try_from(size).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
    let old = json!({"video_codec":"copy","dolby_vision":true});
    let (status, answer) = transcode_answer(&f, &old).await;
    assert_eq!(status, StatusCode::OK);
    let base = answer["playlist_url"].as_str().unwrap();
    let ordinary =
        String::from_utf8(get_bytes(&f, base, "application/vnd.apple.mpegurl").await).unwrap();
    assert!(!ordinary.contains("-init.mp4"));
    let dual = json!({"video_codec":"copy","dolby_vision_profile_7":true});
    let (status, answer) = transcode_answer(&f, &dual).await;
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        return;
    }
    assert_eq!(status, StatusCode::OK);
    let url = answer["playlist_url"].as_str().unwrap();
    let list =
        String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
    let map = list
        .lines()
        .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
        .unwrap();
    assert!(map.ends_with("-init.mp4"));
    let init = get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4").await;
    let at = init.windows(4).position(|b| b == b"dvcC").unwrap() + 4;
    assert_eq!(
        (init[at + 2] >> 1, init[at + 3] & 7, init[at + 4] >> 4),
        (7, 7, 6)
    );
    let cuts: Vec<_> = list.lines().filter(|p| p.ends_with(".m4s")).collect();
    check_seeks(&f, &path, url, &init, &cuts).await;
    for name in ["init.mp4", "0.m4s"] {
        assert!(
            !call(&f, "GET", &url.replace("main.m3u8", name), None)
                .await
                .status()
                .is_success()
        );
    }
    assert_eq!(
        call(&f, "GET", &base.replace("main.m3u8", map), None)
            .await
            .status(),
        404
    );
    assert_eq!(f.transcoder.running_count(), 0);
}

#[tokio::test]
#[ignore = "requires local single-track Profile 7 and Profile 8.1 MP4s"]
async fn vision_fallback_links_require_the_requested_map_and_native_segments() {
    for (sample, mode) in [
        ("MELETE_TEST_PROFILE_7", "profile_8_1"),
        ("MELETE_TEST_PROFILE_7", "base"),
        ("MELETE_TEST_DOLBY_VISION", "base"),
    ] {
        let f = fixture().await;
        let source = f._dir.path().join("library/vision.mp4");
        let size = std::fs::copy(std::env::var_os(sample).unwrap(), &source).unwrap();
        sqlx::query("UPDATE media_files SET rel_path='vision.mp4',size=? WHERE id=1")
            .bind(i64::try_from(size).unwrap())
            .execute(&f.pool)
            .await
            .unwrap();
        let converted = mode == "profile_8_1";
        let (status, answer) = transcode_answer(
            &f,
            &json!({"video_codec":"copy","dolby_vision_fallback":mode,"dolby_vision":converted}),
        )
        .await;
        if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            continue;
        }
        assert_eq!(status, StatusCode::OK, "{sample} {mode}");
        let url = answer["playlist_url"].as_str().unwrap();
        let list =
            String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
        let map = list
            .lines()
            .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
            .unwrap();
        let path = url.replace("main.m3u8", map);
        let init = get_bytes(&f, &path, "video/mp4").await;
        if converted {
            let at = init.windows(4).position(|b| b == b"dvvC").unwrap() + 4;
            assert_eq!(
                (init[at + 2] >> 1, init[at + 3] & 7, init[at + 4] >> 4),
                (8, 5, 1)
            );
        } else {
            assert!(init.windows(4).any(|w| w == b"hvc1"));
            assert!(!init.windows(4).any(|w| matches!(w, b"dvcC" | b"dvvC")));
        }
        let cuts: Vec<_> = list.lines().filter(|p| p.ends_with(".m4s")).collect();
        check_seeks(&f, &source, url, &init, &cuts).await;
        for name in ["init.mp4", "0.m4s"] {
            assert!(
                !call(&f, "GET", &url.replace("main.m3u8", name), None)
                    .await
                    .status()
                    .is_success()
            );
        }
        sqlx::query("DELETE FROM tokens WHERE id=?")
            .bind(f.token_id)
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(call(&f, "GET", &path, None).await.status(), 404);
        assert_eq!(f.transcoder.running_count(), 0);
    }
}

// Hash decoded base pictures separately from the Dolby Vision metadata
// checks above. Keep the MP4 presentation clock across independent seeks.
async fn pictures(path: &std::path::Path, first_only: bool) -> Vec<(i64, String)> {
    let mut decoder = tokio::process::Command::new("ffmpeg");
    decoder
        .args(["-nostdin", "-v", "error", "-xerror", "-copyts"])
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-fps_mode", "passthrough"])
        .args(["-enc_time_base", "1:90000"]);
    if first_only {
        decoder.args(["-frames:v", "1"]);
    }
    let output = decoder
        .args(["-f", "framehash", "-hash", "murmur3", "-"])
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "could not decode HEVC base pictures"
    );
    let mut frames = Vec::new();
    for row in String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let mut fields = row.split(',').map(str::trim);
        let pts = fields.nth(2).unwrap().parse().unwrap();
        let hash = fields.nth(2).unwrap().to_owned();
        frames.push((pts, hash));
    }
    assert!(!frames.is_empty());
    frames
}

async fn check_seeks(f: &Fixture, source: &std::path::Path, url: &str, init: &[u8], cuts: &[&str]) {
    use std::io::{Seek, SeekFrom, Write};

    assert!(!cuts.is_empty());
    let mut seeks = Vec::new();
    for (i, part) in cuts.iter().enumerate().rev() {
        let cut = get_bytes(f, &url.replace("main.m3u8", part), "video/mp4").await;
        assert!(cut.windows(4).any(|w| w == b"mdat"));
        let path = f._dir.path().join(format!("seek-{i}.mp4"));
        std::fs::write(&path, [init, cut.as_slice()].concat()).unwrap();
        let first = pictures(&path, true).await.pop().unwrap();
        seeks.push((path, first));
    }

    // An open GOP can carry leading pictures before the seek point.
    // A fresh decoder skips those. Continuous playback must keep them.
    let joined = f._dir.path().join("joined.mp4");
    let mut file = std::fs::File::create(&joined).unwrap();
    file.write_all(init).unwrap();
    seeks.reverse();
    for (path, _) in &seeks {
        let mut part = std::fs::File::open(path).unwrap();
        part.seek(SeekFrom::Start(init.len() as u64)).unwrap();
        std::io::copy(&mut part, &mut file).unwrap();
    }
    drop(file);
    let actual = pictures(&joined, false).await;
    let expected = pictures(source, false).await;
    assert_eq!(actual.len(), expected.len());
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert!(a.1 == b.1, "base picture {i} changed during playback");
    }
    let mut remaining = actual.iter();
    for (i, (_, first)) in seeks.iter().enumerate() {
        assert!(
            remaining.any(|frame| frame == first),
            "seek {i} did not match playback"
        );
    }
}
