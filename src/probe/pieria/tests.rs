use super::*;
use serde_json::json;

fn report() -> Value {
    json!({"schema":1,"container":"matroska","streams":[],"chapters":[],"attachments":[],"tags":{}})
}

fn from(v: &Value) -> anyhow::Result<Probed> {
    adapter::decode(&serde_json::from_value(v.clone())?)
}

#[test]
fn invalid_or_unmapped_is_never_a_match() {
    let mut r = report();
    r["schema"] = json!(2);
    assert!(from(&r).is_err());
    assert!(from(&json!({})).is_err());
    r["schema"] = json!(1);
    r["streams"] = json!([{"index":0,"id":1,"codec":"pcm","default":true,"forced":false,
        "details":{"kind":"audio","channels":2,"bit_depth":16}}]);
    assert!(from(&r).is_err());
}

#[test]
fn no_tag_keys_titles_or_values_in_differences() {
    let mut r = report();
    r["chapters"] = json!([{"start_ns":0,"end_ns":123456789,"title":"private"}]);
    let a = from(&r).unwrap();
    r["tags"] = json!({"private":"secret"});
    r["chapters"][0]["title"] = json!("another");
    let b = from(&r).unwrap();
    assert_eq!(
        differences(&a, &b).unwrap(),
        BTreeSet::from(["chapters[0].title".into()])
    );
    assert!(differences(&a, &a).unwrap().is_empty());
}

#[test]
fn known_video_duration_bounds_a_late_subtitle() {
    let mut r = report();
    r["duration_ns"] = json!(10_000_000_000u64);
    r["streams"] = json!([{"index":0,"id":1,"codec":"h264","default":true,"forced":false,
        "duration_ns":2_000_000_000,"details":{"kind":"video","width":64,"height":48,
        "profile_name":null,"parameter_sets_in_stream_only":false}}]);
    assert_eq!(from(&r).unwrap().info.duration_seconds, Some(2.));
    r["duration_ns"] = json!(1_000_000_000);
    assert_eq!(from(&r).unwrap().info.duration_seconds, Some(1.));
    r["streams"][0]["index"] = json!(7);
    assert!(from(&r).is_err());
}

#[test]
fn lossless_audio_keeps_bit_depth_and_layout() {
    let mut r = report();
    r["container"] = json!("flac");
    r["streams"] = json!([{"index":0,"id":1,"codec":"flac","language":"und","default":false,
        "forced":false,"details":{"kind":"audio","channels":2,"speakers":6,"bit_depth":24}}]);
    let ff = br#"{"format":{"format_name":"flac"},"streams":[{"index":0,"codec_type":"audio",
       "codec_name":"flac","channels":2,"channel_layout":"stereo","bits_per_raw_sample":"24"}]}"#;
    let a = Probed {
        info: parse(ff).unwrap(),
        chapters: Some(Vec::new()),
    };
    assert_eq!(from(&r).unwrap(), a);
    r["streams"][0]["details"]["speakers"] = Value::Null;
    assert_eq!(
        differences(&a, &from(&r).unwrap()).unwrap(),
        BTreeSet::from(["audio[0].channel_layout".into()])
    );
}

#[tokio::test]
async fn failed_comparison_preserves_the_reference() {
    let dir = tempfile::tempdir().unwrap();
    let file = testing::make_clip(dir.path());
    let reference = probe_with_chapters(Path::new("ffprobe"), &file)
        .await
        .unwrap();
    let expected = reference.clone();
    observe(
        Path::new("/nonexistent/pieria"),
        &file,
        &reference,
        Duration::ZERO,
    )
    .await;
    assert_eq!(reference, expected);
    assert!(reference.info.subtitles[0].forced);
}

#[test]
fn selected_tracks_hdr_and_copy_refusal_reach_the_planner() {
    use crate::transcode::{Hardware, Settings, VideoCodec, plan};
    let mut r = report();
    r["container"] = json!("mp4");
    r["duration_ns"] = json!(20_000_000_000u64);
    r["streams"] = json!([
        {"index":0,"id":1,"codec":"hevc","default":true,"forced":false,
         "details":{"kind":"video","width":3840,"height":2160,"profile_name":null,
         "parameter_sets_in_stream_only":false,"dolby_vision":{"profile":8,"level":6,"compatibility":1}}},
        {"index":1,"id":2,"codec":"aac","default":false,"forced":false,
         "details":{"kind":"audio","channels":2}},
        {"index":2,"id":3,"codec":"subrip","default":false,"forced":true,"language":"fra",
         "details":{"kind":"subtitle","text":true}},
        {"index":3,"id":4,"codec":"eac3","default":true,"forced":false,
         "details":{"kind":"audio","channels":6,"atmos":true}}
    ]);
    let settings = Settings {
        video_codec: Some(VideoCodec::Copy),
        dolby_vision: Some(true),
        ..Settings::default()
    };
    let copy = |info: &MediaInfo| plan("clip.mp4".into(), info, &settings, Hardware::Software);
    let info = from(&r).unwrap().info;
    let found = copy(&info).unwrap();
    assert_eq!((found.video, found.audio), (0, Some(3)));
    assert!(found.fmp4 && found.dolby_vision);
    assert!(info.subtitles[0].forced && info.subtitles[0].text);
    assert_eq!(
        info.audio[1].profile.as_deref(),
        Some("Dolby Digital Plus + Dolby Atmos")
    );
    for (id, picture) in [
        (1, Picture::Hdr10),
        (2, Picture::Sdr),
        (4, Picture::Hlg),
        (6, Picture::Hdr10),
        (0, Picture::DolbyVisionOnly),
    ] {
        r["streams"][0]["details"]["dolby_vision"]["compatibility"] = json!(id);
        assert_eq!(from(&r).unwrap().info.video[0].picture(), picture);
    }
    r["streams"][0]["details"]["parameter_sets_in_stream_only"] = json!(true);
    assert!(copy(&from(&r).unwrap().info).is_err());
}

#[test]
fn differences_are_bounded_even_with_many_chapters() {
    let mut r = report();
    let empty = from(&r).unwrap();
    r["chapters"] = json!(
        (0..100)
            .map(|n| json!({"start_ns":n,"end_ns":n+1}))
            .collect::<Vec<_>>()
    );
    let a = from(&r).unwrap();
    assert_eq!(
        differences(&a, &empty).unwrap(),
        BTreeSet::from(["chapters.count".into()])
    );
    for c in r["chapters"].as_array_mut().unwrap() {
        c["title"] = json!("changed");
    }
    assert_eq!(
        differences(&a, &from(&r).unwrap()).unwrap().len(),
        MAX_FIELDS
    );
}

#[test]
fn prefer_the_average_frame_rate_when_present() {
    let mut r = report();
    r["streams"] = json!([{"index":0,"id":1,"codec":"h264","default":true,"forced":false,"details":{"kind":"video","width":64,"height":48,"frame_rate":[60,1],"average_frame_rate":[30000,1001],"profile_name":null,"parameter_sets_in_stream_only":false}}]);
    assert_eq!(from(&r).unwrap().info.video[0].frame_rate, Some(29.97));
    r["streams"][0]["details"]["average_frame_rate"] = Value::Null;
    assert_eq!(from(&r).unwrap().info.video[0].frame_rate, Some(60.));
}

#[tokio::test]
async fn reads_a_real_report_when_the_cli_is_available() {
    let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = testing::make_clip(dir.path());
    let result = candidate(Path::new(&program), &file, PROBE_TIMEOUT)
        .await
        .unwrap();
    let reference = probe_with_chapters(Path::new("ffprobe"), &file)
        .await
        .unwrap();
    assert_eq!(result.info.subtitles, reference.info.subtitles);
    assert_eq!(result.info.video[0].codec, reference.info.video[0].codec);
    assert_eq!(result.info.audio[0].index, reference.info.audio[0].index);
}

#[test]
fn layouts_and_pixels_are_named_as_ffprobe_names_them() {
    use pieria_probe::speakers::{C, CS, L, LFE1, LS, R, RS};
    let mut r = report();
    r["streams"] = json!([{"index":0,"id":1,"codec":"ac3","default":true,"forced":false,
        "details":{"kind":"audio","channels":0,"speakers":0}}]);
    let front = L | R;
    for (codec, mask, name) in [
        ("ac3", front | LFE1, "2.1"),
        ("ac3", front | C | LFE1, "3.1"),
        ("ac3", front | LS | RS, "quad(side)"),
        ("eac3", front | C | LS | RS | LFE1, "5.1(side)"),
        ("opus", front | LS | RS, "quad"),
        ("opus", front | C | LS | RS, "5.0"),
        ("vorbis", front | C | LS | RS | LFE1, "5.1"),
        ("vorbis", front | C | LS | RS | LFE1 | CS, "6.1"),
        ("aac", front | LS | RS, "quad"),
        ("aac", front | C | LS | RS | LFE1 | CS, "6.1(back)"),
    ] {
        r["streams"][0]["codec"] = json!(codec);
        r["streams"][0]["details"]["speakers"] = json!(mask);
        r["streams"][0]["details"]["channels"] = json!(mask.count_ones());
        let found = from(&r).unwrap().info.audio[0].channel_layout.clone();
        assert_eq!(found.as_deref(), Some(name), "{codec}");
    }

    let colour = |matrix: u8, full: bool| json!({"primaries":1,"transfer":1,"matrix":matrix,"full_range":full});
    for (codec, depth, chroma, colour, name) in [
        ("mpeg2video", Value::Null, "yuv420", Value::Null, "yuv420p"),
        ("h264", json!(8), "yuv420", colour(1, true), "yuvj420p"),
        ("h264", json!(8), "yuv420", colour(1, false), "yuv420p"),
        ("hevc", json!(10), "yuv420", colour(9, true), "yuv420p10le"),
        ("h264", json!(8), "yuv444", colour(0, true), "gbrp"),
        ("h264", json!(10), "yuv444", colour(0, true), "gbrp10le"),
    ] {
        r["streams"] = json!([{"index":0,"id":1,"codec":codec,"default":true,"forced":false,
            "details":{"kind":"video","width":64,"height":48,"profile_name":null,
            "bit_depth":depth,"chroma":chroma,"colour":colour,
            "parameter_sets_in_stream_only":false}}]);
        let found = from(&r).unwrap().info.video[0].pixel_format.clone();
        assert_eq!(found.as_deref(), Some(name), "{codec}");
    }
}

#[test]
fn a_chapter_without_an_end_lasts_until_the_next_one_or_the_end() {
    let mut r = report();
    r["duration_ns"] = json!(1_000_000_000);
    r["chapters"] = json!([{"start_ns":0},{"start_ns":500_000_000}]);
    let chapters = from(&r).unwrap().chapters.unwrap();
    let times: Vec<_> = chapters.iter().map(|c| (c.start, c.end)).collect();
    assert_eq!(times, [(0., 0.5), (0.5, 1.)]);
}

#[test]
fn a_codec_without_a_name_here_is_told_from_a_broken_reply() {
    let mut r = report();
    r["streams"] = json!([{"index":0,"id":1,"codec":"pcm","default":true,"forced":false,
        "details":{"kind":"audio","channels":2,"bit_depth":16}}]);
    assert!(from(&r).unwrap_err().is::<adapter::Unmapped>());
    r["schema"] = json!(2);
    assert!(!from(&r).unwrap_err().is::<adapter::Unmapped>());
}

/// The clips' differences from ffprobe by a real CLI, where a wrong name would log one.
#[tokio::test]
async fn a_real_report_names_layouts_and_pixels_as_ffprobe_does() {
    let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let audio = [
        ("ac3", "2.1"),
        ("ac3", "3.1"),
        ("ac3", "quad(side)"),
        ("ac3", "5.1(side)"),
        ("aac", "quad"),
        ("aac", "5.1"),
        ("aac", "6.1(back)"),
        ("libopus", "quad"),
        ("libopus", "5.1"),
        ("libvorbis", "5.0"),
        ("libvorbis", "6.1"),
    ];
    let video = [
        ("mpeg2video", "yuv420p"),
        ("libx264", "yuvj420p"),
        ("libx264", "yuv420p10le"),
        ("libx264rgb", "bgr0"),
    ];
    let clips = audio
        .iter()
        .map(|(codec, layout)| {
            let filter = format!("anullsrc=r=48000:d=1,aformat=channel_layouts={layout}");
            (codec, ["-c:a", codec], filter, None)
        })
        .chain(video.iter().map(|(codec, pixels)| {
            let filter = "testsrc2=size=160x90:rate=24:duration=1".to_owned();
            (codec, ["-c:v", codec], filter, Some(*pixels))
        }));
    for (n, (codec, encode, filter, pixels)) in clips.enumerate() {
        let file = dir.path().join(format!("{n}.mkv"));
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg.args(["-v", "error", "-f", "lavfi", "-i", &filter]);
        ffmpeg.args(encode);
        if let Some(pixels) = pixels {
            ffmpeg.args(["-pix_fmt", pixels]);
        }
        assert!(ffmpeg.arg(&file).status().await.unwrap().success());
        let reference = probe_with_chapters(Path::new("ffprobe"), &file)
            .await
            .unwrap();
        let other = candidate(Path::new(&program), &file, PROBE_TIMEOUT)
            .await
            .unwrap();
        let wrong: Vec<_> = differences(&reference, &other)
            .unwrap()
            .into_iter()
            .filter(|f| f.ends_with("channel_layout") || f.ends_with("pixel_format"))
            .collect();
        assert!(wrong.is_empty(), "{n} {codec} {filter}: {wrong:?}");
    }
}

#[tokio::test]
async fn a_link_inside_the_library_is_read_through() {
    let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = testing::make_clip(dir.path());
    let link = dir.path().join("link.mkv");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(
        candidate(Path::new(&program), &link, PROBE_TIMEOUT)
            .await
            .is_ok()
    );
}
