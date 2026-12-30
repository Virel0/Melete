//! Exercise the same probe reports the preview receives, including a
//! movie ending on a segment boundary after its last picture.
use super::*;
use serde_json::{Value, json};

fn report(movie: u64, picture: u64) -> Value {
    json!({
        "schema":1, "container":"mp4", "duration_ns":movie, "start_ns":0,
        "chapters":[], "attachments":[], "tags":{},
        "streams":[
            {"index":0, "id":1, "codec":"h264", "default":true, "forced":false,
             "duration_ns":picture, "details":{"kind":"video", "width":160, "height":96,
             "profile_name":"High", "bit_depth":8, "chroma":"yuv420", "hdr10_plus":false, "parameter_sets_in_stream_only":false}},
            {"index":1, "id":2, "codec":"aac", "default":true, "forced":false,
             "duration_ns":movie, "details":{"kind":"audio", "channels":2, "sample_rate":48000,
             "profile":"aac_lc"}}
        ]
    })
}

fn accept(raw: &Value) -> Option<Clip> {
    Clip::supported(
        serde_json::from_value(raw.clone()).unwrap(),
        Quality::Low,
        true,
    )
}

#[test]
fn a_short_sound_tail_never_adds_a_cut_or_stretches_the_picture() {
    let raw = report(12 * SECOND, 11_980_000_000);
    let clip = accept(&raw).unwrap();
    assert!(clip.audio == Audio::BatchedCopy);
    assert_eq!(clip.count(), 2);
    assert!(clip.playlist().contains("#EXTINF:7.980000,\n?convert=1\n"));
    assert!(accept(&report(12_020_000_000, 12 * SECOND)).is_some());
    assert!(accept(&report(12 * SECOND, 12 * SECOND + 1)).is_none());
    assert!(accept(&report(SECOND, SECOND - 1)).is_none());
    assert!(accept(&report(14400 * SECOND + 1, 14400 * SECOND)).is_none());
}

#[test]
fn only_the_copied_mix_can_explain_one_aac_frame_of_tail() {
    for rate in [32000_u64, 44100, 48000] {
        let end = 12 * SECOND + 1024 * SECOND / rate;
        for movie in [end, end + 1] {
            let mut raw = report(movie, 12 * SECOND);
            raw["streams"][1]["details"]["sample_rate"] = json!(rate);
            assert_eq!(accept(&raw).is_some(), movie == end);
        }
    }
    for (field, value) in [
        ("/duration_ns", Value::Null),
        ("/duration_ns", json!(12 * SECOND)),
        ("/details/sample_rate", json!(24000)),
        ("/details/channels", json!(6)),
        ("/details/profile", json!("he_aac")),
        ("/codec", json!("ac3")),
    ] {
        let mut raw = report(12_020_000_000, 12 * SECOND);
        *raw["streams"][1].pointer_mut(field).unwrap() = value;
        assert!(accept(&raw).is_none());
    }
}

#[test]
fn allow_at_most_a_millisecond_of_upward_rounding_without_audio() {
    for delta in [0, 333334, 1000000, 1000001] {
        let mut raw = report(12 * SECOND + delta, 12 * SECOND);
        raw["streams"].as_array_mut().unwrap().pop();
        assert_eq!(accept(&raw).is_some(), delta <= 1000000);
    }
}

#[test]
fn only_a_successful_probe_can_rule_out_conversion() {
    let mut surround = report(12 * SECOND, 12 * SECOND);
    surround["streams"][1]["details"]["channels"] = json!(6);
    let tail = report(12 * SECOND, 11_900_000_000);
    let supported = report(12 * SECOND, 12 * SECOND);
    let mut unknown = supported.clone();
    unknown["schema"] = json!(pieria_probe::SCHEMA + 1);

    for part in [None, Some(0)] {
        let request = Request {
            helper: PathBuf::new(),
            part,
            quality: Quality::Low,
            batch_reads: false,
        };
        let status = |value: &Value| {
            let report = serde_json::from_value(value.clone()).ok();
            match request.clip(report) {
                Ok(_) => StatusCode::OK,
                Err(error) => error.into_response().status(),
            }
        };
        assert_eq!(status(&supported), StatusCode::OK);
        assert_eq!(status(&Value::Null), StatusCode::BAD_GATEWAY);
        assert_eq!(status(&unknown), StatusCode::BAD_GATEWAY);
        for declined in [&surround, &tail] {
            assert_eq!(status(declined), StatusCode::UNPROCESSABLE_ENTITY);
        }
    }
}
