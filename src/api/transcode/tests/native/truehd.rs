use super::*;

async fn source(hevc: bool) -> Fixture {
    let f = fixture().await;
    let path = f._dir.path().join("library/stereo.mkv");
    let mut ff = tokio::process::Command::new("ffmpeg");
    ff.args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=size=160x96:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000",
        "-t",
        "12",
        "-ac",
        "2",
        "-c:a",
        "truehd",
        "-strict",
        "experimental",
        "-threads",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
    ]);
    if hevc {
        ff.args(["libx265","-x265-params","pools=1:frame-threads=1:keyint=144:min-keyint=144:scenecut=0:bframes=0:log-level=error:repeat-headers=0"]);
    } else {
        ff.args(["libx264", "-g", "144", "-bf", "0"]);
    }
    assert!(ff.arg(&path).status().await.unwrap().success());
    sqlx::query("UPDATE media_files SET rel_path='stereo.mkv',size=? WHERE id=1")
        .bind(std::fs::metadata(path).unwrap().len() as i64)
        .execute(&f.pool)
        .await
        .unwrap();
    f
}

async fn playlist(f: &Fixture, settings: Value) -> (String, String) {
    let (status, body) = transcode_answer(f, &settings).await;
    assert_eq!(status, StatusCode::OK);
    let url = body["playlist_url"].as_str().unwrap().to_owned();
    let data = get_bytes(f, &url, "application/vnd.apple.mpegurl").await;
    (url, String::from_utf8(data).unwrap())
}

#[tokio::test]
#[ignore = "requires MELETE_PIERIA_REMUX with TrueHD probe and host AAC support"]
async fn stereo_truehd_uses_the_chosen_track_with_both_video_copies() {
    for hevc in [false, true] {
        let f = source(hevc).await;
        let (url, text) = playlist(
            &f,
            json!({"video_codec":"copy","audio_stream":1,"audio_channels":2}),
        )
        .await;
        let init = if hevc {
            let map = text
                .lines()
                .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
                .unwrap();
            assert!(map.ends_with("-init.mp4"));
            get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4")
                .await
                .to_vec()
        } else {
            Vec::new()
        };
        let parts: Vec<_> = text
            .lines()
            .filter(|l| l.ends_with(if hevc { ".m4s" } else { ".ts" }))
            .collect();
        assert_eq!(parts.len(), 2);
        for part in parts.iter().rev() {
            assert!(part.contains('-'), "{text}");
            let data = get_bytes(
                &f,
                &url.replace("main.m3u8", part),
                if hevc { "video/mp4" } else { "video/mp2t" },
            )
            .await;
            let path = f._dir.path().join(if hevc { "cut.mp4" } else { "cut.ts" });
            std::fs::write(&path, [init.as_slice(), data.as_slice()].concat()).unwrap();
            let info = crate::probe::probe(std::path::Path::new("ffprobe"), &path)
                .await
                .unwrap();
            assert_eq!(info.video[0].codec, if hevc { "hevc" } else { "h264" });
            assert_eq!(info.audio.len(), 1);
            assert_eq!(info.audio[0].codec, "aac");
            assert_eq!(info.audio[0].channels, Some(2));
        }
        assert_eq!(f.transcoder.running_count(), 0);
        sqlx::query("DELETE FROM tokens WHERE id=?")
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
}

#[tokio::test]
#[ignore = "requires an FFmpeg build with the experimental TrueHD encoder"]
async fn stereo_truehd_never_replaces_an_audio_filter_or_other_channel_count() {
    let f = source(false).await;
    for settings in [
        json!({"video_codec":"copy","audio_mode":"dialogue"}),
        json!({"video_codec":"copy","audio_channels":1}),
    ] {
        let (_, text) = playlist(&f, settings).await;
        assert!(text.contains("\n0.ts\n"), "{text}");
    }
    sqlx::query(
        "UPDATE media_probes SET info=json_set(info,'$.audio[0].title','Changed') WHERE file_id=1",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let (_, text) = playlist(&f, json!({"video_codec":"copy","audio_channels":2})).await;
    assert!(text.contains("\n0.ts\n"), "{text}");
}
