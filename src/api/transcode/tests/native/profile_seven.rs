use super::*;

#[tokio::test]
#[ignore = "requires a short single-track dual-layer Profile 7 MP4"]
async fn dual_layer_profile_7_is_opt_in_and_native_only() {
    let f = fixture().await;
    let path = f._dir.path().join("library/dual.mp4");
    let size = std::fs::copy(std::env::var_os("MELETE_TEST_PROFILE_7").unwrap(), path).unwrap();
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
    assert!(!cuts.is_empty());
    for part in cuts.iter().rev() {
        let bytes = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp4").await;
        assert!(bytes.windows(4).any(|w| w == b"mdat"));
    }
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
        let path = f._dir.path().join("library/vision.mp4");
        let size = std::fs::copy(std::env::var_os(sample).unwrap(), path).unwrap();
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
        assert!(!cuts.is_empty());
        for part in cuts.iter().rev() {
            let cut = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp4").await;
            assert!(cut.windows(4).any(|w| w == b"mdat"));
        }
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
