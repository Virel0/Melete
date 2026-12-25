use super::*;

mod m2ts;
mod master_audio;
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

async fn hdr_file(transfer: u8, audio: &str) -> Fixture {
    let f = fixture().await;
    let path = f._dir.path().join("library/hdr.mp4");
    let encoder = format!(
        "pools=1:frame-threads=1:keyint=120:min-keyint=120:scenecut=0:bframes=0:\
         log-level=error:repeat-headers=0:colorprim=9:colormatrix=9:transfer={transfer}"
    );
    let status = tokio::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x96:rate=24:duration=20",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=20:sample_rate=48000",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
        ])
        .arg(encoder)
        .args(["-tag:v", "hvc1", "-c:a", audio, "-ac", "2"])
        .arg(&path)
        .status()
        .await
        .unwrap();
    assert!(status.success());
    sqlx::query("UPDATE media_files SET rel_path='hdr.mp4',size=? WHERE id=1")
        .bind(std::fs::metadata(path).unwrap().len() as i64)
        .execute(&f.pool)
        .await
        .unwrap();
    f
}

#[tokio::test]
async fn hevc_keeps_hdr_and_audio_when_seeking_and_rechecks_the_map() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        return;
    }
    for (transfer, hdr, codec) in [
        (16, "HDR10", "aac"),
        (18, "HLG", "ac3"),
        (16, "HDR10", "eac3"),
    ] {
        let f = hdr_file(transfer, codec).await;
        let url = playlist_url(&f, json!({"video_codec":"copy","audio_codecs":[codec]})).await;
        let playlist =
            String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await).unwrap();
        let map = playlist
            .lines()
            .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
            .unwrap();
        assert!(map.ends_with("-init.mp4"), "{codec}: {playlist}");
        assert!(playlist.contains("#EXT-X-VERSION:7"));
        assert!(!playlist.contains("#EXT-X-DISCONTINUITY"));
        let init_url = url.replace("main.m3u8", map);
        let init = get_bytes(&f, &init_url, "video/mp4").await;
        let parts: Vec<_> = playlist.lines().filter(|l| l.ends_with(".m4s")).collect();
        assert_eq!(parts.len(), 2);
        for part in parts.iter().rev() {
            let media = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp4").await;
            let path = f._dir.path().join("part.mp4");
            std::fs::write(&path, [init.as_slice(), media.as_slice()].concat()).unwrap();
            let info = crate::probe::probe(std::path::Path::new("ffprobe"), &path)
                .await
                .unwrap();
            assert_eq!(info.video[0].codec, "hevc");
            assert_eq!(info.video[0].hdr.as_deref(), Some(hdr));
            assert_eq!(info.audio[0].codec, codec);
        }
        assert_eq!(f.transcoder.running_count(), 0);
        let other = playlist_url(&f, json!({"video_codec":"copy","audio_codecs":[codec]})).await;
        get_bytes(&f, &other, "application/vnd.apple.mpegurl").await;
        assert_eq!(
            call(&f, "GET", &other.replace("main.m3u8", map), None)
                .await
                .status(),
            404
        );
        sqlx::query("DELETE FROM tokens WHERE id=?")
            .bind(f.token_id)
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(call(&f, "GET", &init_url, None).await.status(), 404);
    }
}

#[tokio::test]
#[ignore = "requires MELETE_PIERIA_REMUX and a short Profile 8.1 MP4 sample"]
async fn dolby_vision_requires_a_capable_player_and_survives_seeks() {
    let sample = std::env::var_os("MELETE_TEST_DOLBY_VISION").expect("Profile 8.1 MP4 fixture");
    let f = fixture().await;
    let path = f._dir.path().join("library/vision.mp4");
    let length = std::fs::copy(sample, &path).unwrap();
    sqlx::query("UPDATE media_files SET rel_path='vision.mp4',size=? WHERE id=1")
        .bind(i64::try_from(length).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
    let mut other = None;
    for capable in [false, true] {
        let (status, result) =
            transcode_answer(&f, &json!({"video_codec":"copy","dolby_vision":capable})).await;
        assert_eq!(status, StatusCode::OK);
        let url = result["playlist_url"].as_str().unwrap().to_owned();
        let playlist =
            String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await).unwrap();
        if !capable {
            assert!(!playlist.contains("-init.mp4"));
            other = Some(url);
            continue;
        }
        let map = playlist
            .lines()
            .find_map(|s| s.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
            .unwrap();
        assert!(map.ends_with("-init.mp4"));
        let init = get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4").await;
        for kind in [b"dvh1", b"dvvC", b"hvcC"] {
            assert!(init.windows(4).any(|w| w == kind));
        }
        let parts: Vec<_> = playlist.lines().filter(|s| s.ends_with(".m4s")).collect();
        assert!(!parts.is_empty());
        for part in parts.iter().rev() {
            let cut = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp4").await;
            assert!(cut.windows(4).any(|w| w == b"mdat"));
        }
        assert_eq!(
            call(
                &f,
                "GET",
                &other.as_ref().unwrap().replace("main.m3u8", map),
                None
            )
            .await
            .status(),
            404
        );
        sqlx::query("DELETE FROM tokens WHERE id=?")
            .bind(f.token_id)
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(
            call(&f, "GET", &url.replace("main.m3u8", map), None)
                .await
                .status(),
            404
        );
    }
}

#[tokio::test]
#[ignore = "requires a DV MP4 with in-band-only parameter sets and MELETE_PIERIA_REMUX"]
async fn in_band_vision_never_falls_through_to_ordinary_copy() {
    let sample = std::env::var_os("MELETE_TEST_IN_BAND").expect("in-band Dolby Vision fixture");
    let f = fixture().await;
    let path = f._dir.path().join("library/inband.mp4");
    let size = std::fs::copy(sample, &path).unwrap();
    sqlx::query("UPDATE media_files SET rel_path='inband.mp4',size=? WHERE id=1")
        .bind(i64::try_from(size).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
    let settings = json!({"video_codec":"copy","audio_codecs":["eac3"],"audio_channels":8});
    let (status, _) = transcode_answer(&f, &settings).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut enabled = settings;
    enabled["dolby_vision"] = json!(true);
    let (status, result) = transcode_answer(&f, &enabled).await;
    assert_eq!(status, StatusCode::OK);
    let url = result["playlist_url"].as_str().unwrap();
    let text =
        String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
    let map = text
        .lines()
        .find_map(|line| line.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
        .unwrap();
    assert!(map.ends_with("-init.mp4"));
    let data = get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4").await;
    assert!(data.windows(4).any(|w| w == b"dvh1"));
    let cuts: Vec<_> = text.lines().filter(|s| s.ends_with(".m4s")).collect();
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
    assert_eq!(f.transcoder.running_count(), 0);
}

mod truehd;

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

#[tokio::test]
async fn m2ts_copies_the_selected_tracks_with_a_normalized_clock() {
    let f = fixture().await;
    let path = f._dir.path().join("library/transport.m2ts");
    let ok = tokio::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=192x108:rate=24:duration=10",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=10:sample_rate=48000",
            "-c:v",
            "libx264",
            "-g",
            "48",
            "-sc_threshold",
            "0",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-mpegts_m2ts_mode",
            "1",
            "-f",
            "mpegts",
        ])
        .arg(&path)
        .status()
        .await
        .unwrap();
    assert!(ok.success());
    sqlx::query("UPDATE media_files SET rel_path='transport.m2ts',size=? WHERE id=1")
        .bind(std::fs::metadata(&path).unwrap().len() as i64)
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
    let url = body["playlist_url"].as_str().unwrap().to_owned();
    let text =
        String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await).unwrap();
    assert_eq!(
        call(&f, "GET", &url.replace("main.m3u8", "0.ts"), None)
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let parts: Vec<_> = text.lines().filter(|l| l.ends_with(".ts")).collect();
    assert_eq!(parts.len(), 2, "{text}");
    assert!(parts[0].ends_with("-0.ts"), "{text}");
    for part in parts.iter().rev() {
        let data = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp2t").await;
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
