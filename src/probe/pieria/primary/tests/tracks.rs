use super::*;

fn report() -> Value {
    json!({"schema":1,"container":"matroska","duration_ns":2021000000,"start_ns":0,
        "bit_rate":512000,"chapters":[],"attachments":[],"tags":{},
        "streams":[
          {"index":0,"id":1,"codec":"hevc","default":false,"forced":false,
           "duration_ns":2000000000,"details":{"kind":"video","width":96,"height":64,
             "frame_rate":[24,1],"average_frame_rate":[24,1],"profile":2,"profile_name":"Main 10",
             "bit_depth":10,"chroma":"yuv420","dolby_vision":null,"hdr":"pq","hdr10_plus":false,"parameter_sets_in_stream_only":false,
             "colour":{"primaries":9,"transfer":16,"matrix":9,"full_range":false}}},
          {"index":1,"id":2,"codec":"aac","default":true,"forced":false,
           "duration_ns":2021000000,"details":{"kind":"audio","channels":6,"sample_rate":48000,
             "speakers":63,"profile":"aac_lc"}},
          {"index":2,"id":3,"codec":"subrip","default":false,"forced":true,"language":"fre","title":"Signs",
           "duration_ns":700000000,"details":{"kind":"subtitle","text":true}},
          {"index":3,"id":4,"codec":"ass","default":true,"forced":false,"language":"eng",
           "duration_ns":2000000000,"details":{"kind":"subtitle","text":true}}]})
}

#[test]
fn preserve_subtitle_choices_and_surround() {
    let raw = report();
    let info = accept(&serde_json::to_vec(&raw).unwrap()).unwrap().info;
    assert_eq!(info.video[0].hdr.as_deref(), Some("HDR10"));
    assert_eq!(info.audio[0].channel_layout.as_deref(), Some("5.1"));
    let [first, second] = info.subtitles.as_slice() else {
        panic!("lost subtitle");
    };
    assert_eq!(first.title.as_deref(), Some("Signs"));
    assert_eq!(first.language.as_deref(), Some("fre"));
    assert!(first.text && first.forced && !first.default);
    assert_eq!(second.index, 3);
    assert_eq!(second.codec, "ass");
    assert!(second.text && !second.forced && second.default);
}

#[test]
fn refuse_conflicting_or_unsupported_tracks() {
    let raw = report();
    for (field, value) in [
        ("/streams/0/details/profile", json!(1)),
        ("/streams/0/details/bit_depth", json!(8)),
        ("/streams/0/details/hdr10_plus", json!(true)),
        ("/streams/0/details/hdr", Value::Null),
        ("/streams/0/details/hdr", json!("hlg")),
        ("/streams/0/details/colour/matrix", json!(1)),
        ("/streams/0/details/colour/transfer", json!(1)),
        ("/streams/0/details/colour/full_range", json!(true)),
        (
            "/streams/0/details/dolby_vision",
            json!({"profile":8,"compatibility":1}),
        ),
        ("/streams/1/details/speakers", Value::Null),
        ("/streams/1/details/speakers", json!(1959)),
        ("/streams/2/duration_ns", Value::Null),
        ("/streams/2/duration_ns", json!(2001000000)),
        ("/streams/2/duration_ns", json!(700000001)),
        ("/streams/2/details/text", json!(false)),
        ("/streams/2/title", json!("a".repeat(257))),
        ("/streams/2/title", json!("line\nbreak")),
        ("/streams/2/language", json!("en-US")),
        ("/streams/3/id", json!(3)),
        ("/streams/3/index", json!(2)),
        ("/streams/3/codec", json!("pgs")),
    ] {
        let mut changed = raw.clone();
        *changed
            .pointer_mut(field)
            .unwrap_or_else(|| panic!("missing field {field}")) = value;
        assert!(
            accept(&serde_json::to_vec(&changed).unwrap()).is_err(),
            "{field}"
        );
    }
    let mut flac = raw;
    flac["streams"][1]["codec"] = json!("flac");
    flac["streams"][1]["details"]["profile"] = Value::Null;
    flac["streams"][1]["details"]["bit_depth"] = json!(16);
    assert!(accept(&serde_json::to_vec(&flac).unwrap()).is_err());
}

#[tokio::test]
#[ignore = "needs FFmpeg with libx265 and MELETE_TEST_PIERIA"]
async fn compare_generated_matroska_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let program = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let text = dir.path().join("sample.srt");
    std::fs::write(&text, "1\n00:00:00,100 --> 00:00:00,700\nSample.\n").unwrap();
    let path = dir.path().join("clip.mkv");
    for (audio, layout) in [("aac", "5.1"), ("ac3", "5.1(side)"), ("aac", "7.1")] {
        assert!(Command::new("ffmpeg")
            .args(["-nostdin","-v","error","-y","-f","lavfi","-i","testsrc2=r=24:s=96x64:d=1",
                "-f","lavfi","-i",&format!("anullsrc=r=48000:cl={layout}:d=1"),"-i"])
            .arg(&text)
            .args(["-c:v","libx265","-pix_fmt","yuv420p10le","-x265-params",
                "log-level=error:pools=none:frame-threads=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc",
                "-c:a",audio,"-c:s","srt","-metadata:s:s:0","title=Signs",
                "-metadata:s:s:0","language=eng","-disposition:s:0","forced"])
            .arg(&path).status().await.unwrap().success());
        let expected = chapters::reference(Path::new("ffprobe"), &path)
            .await
            .unwrap();
        assert_eq!(expected.info.video[0].hdr.as_deref(), Some("HDR10"));
        let found = prefer(Path::new(&program), &path, async {
            panic!("unexpected fallback for {layout}")
        })
        .await
        .unwrap();
        assert_eq!(found, expected);
    }
}
