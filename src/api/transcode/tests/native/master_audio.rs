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
    check_beds(&[
        ("xll-stereo.dtshd", 2),
        ("xll-prediction.dtshd", 6),
        ("xll-71.dtshd", 8),
        ("xll-prediction.dtshd", 2),
        ("xll-71.dtshd", 2),
    ])
    .await;
}

#[tokio::test]
#[ignore = "requires the Pieria DTS fixtures and host stereo mix selectors"]
async fn master_audio_mixes_three_front_and_side_quad_to_stereo() {
    check_beds(&[("xll-common.dtshd", 2), ("xll-16bit.dtshd", 2)]).await;
}

async fn check_beds(beds: &[(&str, i64)]) {
    let root = std::path::PathBuf::from(std::env::var_os("MELETE_TEST_DTS_FIXTURES").unwrap());
    for &(name, channels) in beds {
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
async fn master_audio_with_a_missing_tail_plays_to_the_end() {
    assert!(std::env::var_os("MELETE_PIERIA_REMUX").is_some());
    let root = std::path::PathBuf::from(std::env::var_os("MELETE_TEST_DTS_FIXTURES").unwrap());
    // The sound stops one second into the second cut. The rest must be silent, not
    // missing or refused, or playback would stop before the picture ends.
    let f = source(&root.join("xll-stereo.dtshd"), Picture::Avc, "7").await;
    let settings = json!({"video_codec":"copy","audio_stream":1,"audio_channels":2});
    let (status, body) = transcode_answer(&f, &settings).await;
    assert_eq!(status, StatusCode::OK);
    let url = body["playlist_url"].as_str().unwrap();
    let text =
        String::from_utf8(get_bytes(&f, url, "application/vnd.apple.mpegurl").await).unwrap();
    let parts: Vec<_> = text.lines().filter(|l| l.ends_with(".ts")).collect();
    assert_eq!(parts.len(), 2, "{text}");
    assert!(parts.iter().all(|part| part.contains('-')), "{text}");
    for (part, sounding) in parts.into_iter().zip([6, 1]) {
        let data = get_bytes(&f, &url.replace("main.m3u8", part), "video/mp2t").await;
        let path = f._dir.path().join("cut.ts");
        std::fs::write(&path, data).unwrap();
        let decode = |map: &'static str, format: &'static [&'static str]| {
            tokio::process::Command::new("ffmpeg")
                .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                .arg(&path)
                .args(["-map", map])
                .args(format)
                .arg("-")
                .output()
        };
        let picture = decode("0:v", &["-f", "framemd5"]).await.unwrap();
        assert!(picture.status.success());
        let frames = String::from_utf8(picture.stdout).unwrap();
        assert_eq!(frames.lines().filter(|l| !l.starts_with('#')).count(), 144);
        let sound = decode("0:a", &["-f", "s16le"]).await.unwrap();
        assert!(sound.status.success());
        // Two bytes for each of two channels, 48,000 times a second.
        let second = 48_000 * 4;
        let seconds = sound.stdout.len() as f64 / f64::from(second);
        assert!((seconds - 6.0).abs() < 0.1, "{seconds}");
        let quiet = |s: &[u8]| {
            s.as_chunks::<2>()
                .0
                .iter()
                .all(|v| i16::from_le_bytes(*v).unsigned_abs() < 4)
        };
        let blocks: Vec<_> = sound.stdout.chunks_exact(second as usize / 2).collect();
        assert!(blocks[..sounding * 2 - 1].iter().all(|b| !quiet(b)));
        // Half a second for the encoder to settle after the last sound.
        assert!(
            blocks[(sounding * 2 + 1).min(blocks.len())..]
                .iter()
                .all(|b| quiet(b))
        );
    }
}
