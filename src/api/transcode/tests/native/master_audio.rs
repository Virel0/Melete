//! Synthetic DTS-HD Master Audio frames from Pieria's DTS test suite.
//! The helper never receives a local file name.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Picture {
    Avc,
    OpenAvc,
    Mp4Avc,
    Hevc,
}

async fn source(asset: &std::path::Path, picture: Picture, audio_seconds: &str) -> Fixture {
    let f = fixture().await;
    let name = if picture == Picture::Mp4Avc {
        "lossless.mp4"
    } else {
        "lossless.mkv"
    };
    let path = f._dir.path().join("library").join(name);
    let mut ff = tokio::process::Command::new("ffmpeg");
    ff.args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=size=160x96:rate=24",
        "-stream_loop",
        "-1",
        "-f",
        "dts",
        "-t",
        audio_seconds,
        "-i",
    ])
    .arg(asset)
    .args(["-t", "12", "-c:a", "copy", "-c:v"]);
    if picture == Picture::Hevc {
        ff.args(["libx265","-x265-params","pools=1:frame-threads=1:keyint=144:min-keyint=144:scenecut=0:bframes=0:log-level=error:repeat-headers=0"]);
    } else if matches!(picture, Picture::OpenAvc | Picture::Mp4Avc) {
        ff.args([
            "libx264",
            "-x264-params",
            "open-gop=1:keyint=48:min-keyint=48:scenecut=0:bframes=3:b-adapt=0",
            "-force_key_frames",
            "0,8",
            "-forced-idr",
            "1",
        ]);
    } else {
        ff.args(["libx264", "-g", "144", "-bf", "0"]);
    }
    assert!(ff.arg(&path).status().await.unwrap().success());
    sqlx::query("UPDATE media_files SET rel_path=?,size=? WHERE id=1")
        .bind(name)
        .bind(std::fs::metadata(path).unwrap().len() as i64)
        .execute(&f.pool)
        .await
        .unwrap();
    f
}

#[tokio::test]
#[ignore = "requires the Pieria DTS fixtures and MELETE_PIERIA_REMUX"]
async fn master_audio_uses_the_chosen_bed_for_both_video_copies() {
    let root = std::path::PathBuf::from(std::env::var_os("MELETE_TEST_DTS_FIXTURES").unwrap());
    for (name, channels) in [
        ("xll-stereo.dtshd", 2),
        ("xll-prediction.dtshd", 6),
        ("xll-71.dtshd", 8),
    ] {
        for (picture, opt_in) in [
            (Picture::Avc, false),
            (Picture::Hevc, false),
            (Picture::Avc, true),
            (Picture::OpenAvc, true),
            (Picture::Mp4Avc, true),
        ] {
            let hevc = picture == Picture::Hevc;
            if opt_in && channels != 8 {
                continue;
            }
            let fragmented = hevc || opt_in;
            let f = source(&root.join(name), picture, "12").await;
            let mut settings =
                json!({"video_codec":"copy","audio_stream":1,"audio_channels":channels});
            if opt_in {
                settings["avc_fmp4"] = json!(true);
            }
            let (status, body) = transcode_answer(&f, &settings).await;
            assert_eq!(status, StatusCode::OK);
            let url = body["playlist_url"].as_str().unwrap().to_owned();
            let text =
                String::from_utf8(get_bytes(&f, &url, "application/vnd.apple.mpegurl").await)
                    .unwrap();
            if std::env::var_os("MELETE_PIERIA_REMUX").is_none() || (!fragmented && channels == 8) {
                assert!(!text.contains("-init.mp4") && !text.contains("-0.ts"));
                continue;
            }
            if matches!(picture, Picture::OpenAvc | Picture::Mp4Avc) {
                // Six seconds is an open group. Only eight seconds resets references.
                assert!(text.contains("#EXTINF:8.000000,"));
            }
            let init = if fragmented {
                let map = text
                    .lines()
                    .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'))
                    .unwrap();
                assert!(map.ends_with("-init.mp4"));
                get_bytes(&f, &url.replace("main.m3u8", map), "video/mp4").await
            } else {
                Vec::new()
            };
            let parts: Vec<_> = text
                .lines()
                .filter(|l| l.ends_with(if fragmented { ".m4s" } else { ".ts" }))
                .collect();
            assert_eq!(parts.len(), 2);
            for part in parts.iter().rev() {
                assert!(part.contains('-'), "{text}");
                let data = get_bytes(
                    &f,
                    &url.replace("main.m3u8", part),
                    if fragmented {
                        "video/mp4"
                    } else {
                        "video/mp2t"
                    },
                )
                .await;
                let path = f
                    ._dir
                    .path()
                    .join(if fragmented { "cut.mp4" } else { "cut.ts" });
                std::fs::write(&path, [init.as_slice(), data.as_slice()].concat()).unwrap();
                let info = crate::probe::probe(std::path::Path::new("ffprobe"), &path)
                    .await
                    .unwrap();
                assert_eq!(info.video.len(), 1);
                assert_eq!(info.video[0].codec, if hevc { "hevc" } else { "h264" });
                assert_eq!(info.audio.len(), 1);
                assert_eq!(info.audio[0].codec, "aac");
                assert_eq!(info.audio[0].channels, Some(channels));
                if channels == 8 {
                    assert_eq!(info.audio[0].channel_layout.as_deref(), Some("7.1"));
                }
                assert!(
                    tokio::process::Command::new("ffmpeg")
                        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                        .arg(path)
                        .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
                        .status()
                        .await
                        .unwrap()
                        .success()
                );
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
}

#[tokio::test]
#[ignore = "requires the Pieria DTS fixtures and MELETE_PIERIA_REMUX"]
async fn master_audio_with_a_missing_tail_keeps_the_ordinary_playlist() {
    assert!(std::env::var_os("MELETE_PIERIA_REMUX").is_some());
    let root = std::path::PathBuf::from(std::env::var_os("MELETE_TEST_DTS_FIXTURES").unwrap());
    // The first six seconds alone pass. A partial second cut must not
    // leave the player with a native playlist that cannot finish.
    let f = source(&root.join("xll-stereo.dtshd"), Picture::Avc, "7").await;
    let settings = json!({"video_codec":"copy","audio_stream":1,"audio_channels":2});
    let (status, body) = transcode_answer(&f, &settings).await;
    assert_eq!(status, StatusCode::OK);
    let url = body["playlist_url"].as_str().unwrap();
    let data = get_bytes(&f, url, "application/vnd.apple.mpegurl").await;
    assert!(String::from_utf8(data).unwrap().contains("\n0.ts\n"));
}
