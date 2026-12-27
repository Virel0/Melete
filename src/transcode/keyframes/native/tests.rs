use super::*;
use pieria_probe::Keyframe;
use serde_json::json;

fn movie() -> (Report, KeyframeList) {
    let report = serde_json::from_value(json!({
        "schema":1,"container":"mp4","start_ns":0,"duration_ns":19_000_000_000_u64,
        "streams":[{"index":0,"id":1,"codec":"h264","default":true,"forced":false,
            "duration_ns":19_000_000_000_u64,"details":{"kind":"video","width":64,"height":48,
            "profile_name":"High","frame_rate":[24,1],"reorder_frames":2,
            "parameter_sets_in_stream_only":false,"interlaced":false}}],
        "chapters":[],"attachments":[],"tags":{}
    }))
    .unwrap();
    let list = KeyframeList {
        schema: pieria_probe::SCHEMA,
        stream: 0,
        start_ns: Some(0),
        frame_rate: Some((24, 1)),
        reorder_frames: Some(2),
        keyframes: [0, 5, 10, 15]
            .map(|t| Keyframe {
                pts_ns: t * 1_000_000_000,
                dts_ns: Some(t * 1_000_000_000 - 83_333_333),
            })
            .to_vec(),
    };
    (report, list)
}

#[test]
fn comparisons_and_other_formats_keep_the_reference() {
    let cli = PathBuf::from("/bin/pieria");
    let mp4 = Path::new("movie.Mp4");
    assert_eq!(choose(mp4, cli.clone(), false), Some(cli.clone()));
    assert!(choose(mp4, cli.clone(), true).is_none());
    assert!(choose(mp4, "pieria".into(), false).is_none());
    assert!(choose(Path::new("clip.ts"), cli, false).is_none());
}

#[test]
fn require_the_same_single_video_and_clock() {
    let (mut report, list) = movie();
    assert!(pieria_copy_index(&report, list.clone(), 1, 19.).is_err());
    assert!(pieria_copy_index(&report, list.clone(), 0, 18.).is_err());
    assert!(pieria_copy_index(&report, list.clone(), 0, f64::NAN).is_err());
    let mut second = report.streams[0].clone();
    second.index = 1;
    report.streams.push(second);
    assert!(pieria_copy_index(&report, list.clone(), 0, 19.).is_err());
    report.streams.pop();
    report.container = Container::MpegTs;
    assert!(pieria_copy_index(&report, list.clone(), 0, 19.).is_err());
}

#[test]
fn reject_ambiguous_seeks() {
    let (report, list) = movie();
    let plan = |keys: &KeyframeList| pieria_copy_index(&report, keys.clone(), 0, 19.);
    let selected = plan(&list).unwrap();
    assert_eq!(selected.audio_from[1], 4.916667);
    let mut keys = list.clone();
    keys.keyframes[1] = Keyframe {
        pts_ns: 6_000_000_000,
        dts_ns: Some(5_916_666_667),
    };
    assert_eq!(plan(&keys).unwrap().starts, [0., 6., 10., 15.]);
    // A decode-time seek to 6 s and a presentation-time seek now disagree.
    keys.keyframes[1].pts_ns += 1;
    assert!(plan(&keys).is_err());
    keys.keyframes[1].dts_ns = None;
    assert!(plan(&keys).is_err());
    keys.keyframes[1].dts_ns = Some(i64::MIN);
    assert!(plan(&keys).is_err());
    let mut keys = list.clone();
    keys.keyframes[0].pts_ns += 1;
    assert!(plan(&keys).is_err());
    let mut keys = list;
    keys.reorder_frames = None;
    assert!(plan(&keys).is_err());
}

#[test]
fn keep_the_gap_limit_and_require_explicit_matching_timestamps() {
    let (mut report, mut list) = movie();
    let plan = |keys: &KeyframeList| pieria_copy_index(&report, keys.clone(), 0, 19.);
    let mut bad = list.clone();
    bad.keyframes[2].dts_ns = None;
    assert!(plan(&bad).is_err());
    bad = list.clone();
    bad.stream = 1;
    assert!(plan(&bad).is_err());
    bad = list.clone();
    bad.frame_rate = Some((25, 1));
    assert!(plan(&bad).is_err());
    bad = list.clone();
    bad.keyframes[1].dts_ns = Some(0);
    assert!(plan(&bad).is_err());
    report.streams[0].duration_ns = Some(31_000_000_000);
    report.duration_ns = report.streams[0].duration_ns;
    list.keyframes.truncate(1);
    assert!(pieria_copy_index(&report, list, 0, 31.).is_err());
}
