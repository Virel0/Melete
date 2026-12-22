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
