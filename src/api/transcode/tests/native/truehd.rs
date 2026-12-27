use super::*;

const TONES: [u32; 6] = [220, 330, 440, 60, 550, 660];

async fn source(hevc: bool, surround: bool) -> Fixture {
    source_at(hevc, surround, 48_000).await
}

async fn source_at(hevc: bool, surround: bool, rate: u32) -> Fixture {
    let tone = if surround {
        let exprs = TONES.map(|hz| format!("0.1*sin(2*PI*{hz}*t)")).join("|");
        format!("aevalsrc=exprs={exprs}:c=5.1(side):s={rate}")
    } else {
        format!("sine=frequency=440:sample_rate={rate}")
    };
    let f = fixture().await;
    let path = f._dir.path().join("library/bed.mkv");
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
        &tone,
        "-t",
        "12",
        "-channel_layout",
        if surround { "5.1(side)" } else { "stereo" },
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
    sqlx::query("UPDATE media_files SET rel_path='bed.mkv',size=? WHERE id=1")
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
    check_copies(2, false).await;
}

#[tokio::test]
async fn surround_truehd_retains_all_speakers_with_both_video_copies() {
    if std::env::var_os("MELETE_PIERIA_REMUX").is_some() {
        check_copies(6, true).await;
    } else {
        let f = source(false, true).await;
        let (_, text) = playlist(&f, json!({"video_codec":"copy","audio_channels":6})).await;
        assert!(text.contains("\n0.ts\n"), "{text}");
    }
}

#[tokio::test]
#[ignore = "requires MELETE_PIERIA_REMUX with host stereo mix support"]
async fn surround_truehd_stereo_mix_preserves_dialogue_and_bass_on_both_copies() {
    check_copies(2, true).await;
}

#[tokio::test]
#[ignore = "requires MELETE_PIERIA_REMUX with high-rate lossless conversion"]
async fn high_rate_truehd_preserves_speakers_and_the_normal_stereo_mix() {
    check_rate(6, true, 96_000).await;
    check_rate(2, true, 96_000).await;
    check_rate(2, false, 96_000).await;
}

#[tokio::test]
#[ignore = "requires MELETE_PIERIA_REMUX with 192 kHz TrueHD conversion"]
async fn truehd_192_preserves_speakers_and_the_normal_stereo_mix() {
    check_rate(6, true, 192_000).await;
    check_rate(2, true, 192_000).await;
    check_rate(2, false, 192_000).await;
}

async fn check_copies(channels: i64, surround: bool) {
    check_rate(channels, surround, 48_000).await;
}

async fn check_rate(channels: i64, surround: bool, rate: u32) {
    for hevc in [false, true] {
        let f = source_at(hevc, surround, rate).await;
        let (url, text) = playlist(
            &f,
            json!({"video_codec":"copy","audio_stream":1,"audio_channels":channels}),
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
            assert_eq!(info.audio[0].channels, Some(channels));
            if surround {
                check_speakers(&path, channels == 2).await;
            }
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
    let f = source(false, false).await;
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

// Decode a second away from both cut boundaries. AAC codes the centre first
// while interleaved PCM places it third. Checking the count misses swaps.
async fn check_speakers(path: &std::path::Path, stereo: bool) {
    let out = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(path)
        .args([
            "-ss", "1", "-t", "1", "-map", "0:a:0", "-f", "f32le", "pipe:1",
        ])
        .output()
        .await
        .unwrap();
    assert!(out.status.success());
    let stride = if stereo { 8 } else { 24 };
    assert_eq!(out.stdout.len(), 48_000 * stride);
    let amplitude = |channel: usize, hz: u32| {
        let mut phase = (0., 0.);
        for (n, frame) in out.stdout.chunks_exact(stride).enumerate() {
            let offset = channel * 4;
            let sample = f32::from_le_bytes(frame[offset..offset + 4].try_into().unwrap());
            let (sin, cos) =
                (std::f64::consts::TAU * f64::from(hz) * (n as f64 / 48_000.)).sin_cos();
            phase.0 += sin * f64::from(sample);
            phase.1 += cos * f64::from(sample);
        }
        phase.0.hypot(phase.1) / 24_000.
    };
    for (input, hz) in TONES.into_iter().enumerate() {
        if stereo {
            // Each original tone has amplitude 0.1. Allow for AAC losses.
            for (side, weights) in [
                [0.34125, 0., 0.34125, 0.07625, 0.24126, 0.],
                [0., 0.34125, 0.34125, 0.07625, 0., 0.24126],
            ]
            .into_iter()
            .enumerate()
            {
                let measured = amplitude(side, hz);
                assert!(
                    (measured - 0.1 * weights[input]).abs() < 0.006,
                    "side {side} at {hz} Hz measured {measured}"
                );
            }
        } else {
            let measured = amplitude(input, hz);
            assert!(
                (0.05..0.15).contains(&measured),
                "channel {input} at {hz} Hz measured {measured}"
            );
        }
    }
}

#[tokio::test]
async fn surround_truehd_leaves_dialogue_and_level_filters_to_the_existing_route() {
    let f = source(false, true).await;
    if std::env::var_os("MELETE_PIERIA_REMUX").is_none() {
        let (_, text) = playlist(&f, json!({"video_codec":"copy","audio_channels":2})).await;
        assert!(text.contains("\n0.ts\n"), "{text}");
    }
    for settings in [
        json!({"video_codec":"copy","audio_channels":2,"audio_mode":"dialogue"}),
        json!({"video_codec":"copy","audio_channels":6,"audio_mode":"levelled"}),
    ] {
        let (_, text) = playlist(&f, settings).await;
        assert!(text.contains("\n0.ts\n"), "{text}");
    }
}
