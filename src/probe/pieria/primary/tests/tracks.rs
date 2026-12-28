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

fn bilingual() -> Value {
    let mut raw = report();
    let mut dub = raw["streams"][1].clone();
    dub["language"] = json!("fra");
    dub["title"] = json!("Français");
    dub["duration_ns"] = json!(2_030_000_000_u64);
    raw["duration_ns"] = dub["duration_ns"].clone();
    raw["streams"][1]["default"] = json!(false);
    raw["streams"][1]["language"] = json!("eng");
    let streams = raw["streams"].as_array_mut().unwrap();
    streams.insert(2, dub);
    for (index, track) in streams.iter_mut().enumerate() {
        track["index"] = json!(index);
        track["id"] = json!(index + 1);
    }
    raw
}

#[test]
fn keep_both_audio_choices_and_the_picture_clock() {
    let raw = bilingual();
    let info = accept(&serde_json::to_vec(&raw).unwrap()).unwrap().info;
    let [first, second] = info.audio.as_slice() else {
        panic!("lost audio");
    };
    assert_eq!(first.language.as_deref(), Some("eng"));
    assert!(!first.default && second.default);
    assert_eq!(second.language.as_deref(), Some("fra"));
    assert_eq!(second.title.as_deref(), Some("Français"));
    assert_eq!(second.index, 2);
    assert_eq!(info.subtitles[0].index, 3);
    assert_eq!(info.duration_seconds, Some(2.0));
}

#[test]
fn decline_the_whole_file_if_either_audio_track_is_uncertain() {
    for (field, value) in [
        ("/streams/1/duration_ns", json!(1979000000)),
        ("/streams/2/duration_ns", Value::Null),
        ("/streams/2/duration_ns", json!(2029000000)),
        ("/streams/2/forced", json!(true)),
        ("/streams/2/id", json!(2)),
        ("/streams/2/details/speakers", json!(1959)),
        ("/streams/2/details/sample_rate", json!(44100)),
        ("/streams/2/title", json!("Bad\nlabel")),
        ("/streams/2/title", json!("x".repeat(257))),
        ("/streams/2/language", json!("fr-FR")),
    ] {
        let mut raw = bilingual();
        *raw.pointer_mut(field).unwrap() = value;
        assert!(
            accept(&serde_json::to_vec(&raw).unwrap()).is_err(),
            "{field}"
        );
    }
    let mut third = bilingual();
    third["streams"][3] = third["streams"][1].clone();
    third["streams"][3]["index"] = json!(3);
    third["streams"][3]["id"] = json!(4);
    assert!(accept(&serde_json::to_vec(&third).unwrap()).is_err());
}

#[tokio::test]
#[ignore = "needs FFmpeg with libx264 and MELETE_TEST_PIERIA"]
async fn compare_generated_matroska_dub() {
    let dir = tempfile::tempdir().unwrap();
    let program = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let path = dir.path().join("dub.mkv");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=r=24:s=96x64:d=1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo:d=1",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "1:a",
                "-c:v",
                "libx264",
                "-c:a:0",
                "ac3",
                "-c:a:1",
                "aac",
                "-metadata:s:a:0",
                "language=eng",
                "-metadata:s:a:1",
                "language=fra",
                "-metadata:s:a:1",
                "title=Français",
                "-disposition:a:0",
                "0",
                "-disposition:a:1",
                "default"
            ])
            .arg(&path)
            .status()
            .await
            .unwrap()
            .success()
    );
    let expected = chapters::reference(Path::new("ffprobe"), &path)
        .await
        .unwrap();
    let found = prefer(Path::new(&program), &path, async {
        panic!("unexpected fallback for the second language")
    })
    .await
    .unwrap();
    assert_eq!(found, expected);
    assert_eq!(found.info.audio.len(), 2);
    assert_eq!(found.info.audio[1].title.as_deref(), Some("Français"));
    assert!(found.info.audio[1].default);
}

fn translations(count: usize) -> Value {
    let mut raw = bilingual();
    let streams = raw["streams"].as_array_mut().unwrap();
    // A caption precedes the first mix. The dub is between the first
    // pair and all further translations.
    let [video, original, dub, signs, full] = streams.as_slice() else {
        panic!("expected two mixes and two captions");
    };
    *streams = vec![
        video.clone(),
        signs.clone(),
        original.clone(),
        full.clone(),
        dub.clone(),
    ];
    for _ in 2..count {
        streams.push(streams[1].clone());
    }
    for (i, s) in streams.iter_mut().enumerate() {
        s["index"] = json!(i);
        s["id"] = json!(100 - i);
    }
    raw
}

#[test]
fn translations_keep_file_indexes_even_around_dubs() {
    for count in [2, 3, 16] {
        let bytes = serde_json::to_vec(&translations(count)).unwrap();
        let info = accept(&bytes).unwrap().info;
        assert_eq!(info.audio[0].index, 2);
        assert_eq!(info.audio[1].index, 4);
        assert!(info.audio[1].default);
        assert_eq!(info.subtitles.len(), count);
        assert_eq!(info.subtitles[0].index, 1);
        assert!(info.subtitles[0].forced);
        assert_eq!(info.subtitles[1].index, 3);
        assert!(info.subtitles[1].default);
    }
}

#[test]
fn refuse_the_file_if_the_last_translation_is_uncertain() {
    let mut raw = translations(17);
    // Seventeen captions and just one mix still fit the overall track
    // limit, so also check the per-kind limit.
    raw["streams"].as_array_mut().unwrap().remove(4);
    for (i, s) in raw["streams"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        s["index"] = json!(i);
    }
    raw["duration_ns"] = raw["streams"][2]["duration_ns"].clone();
    assert!(accept(&serde_json::to_vec(&raw).unwrap()).is_err());
    raw["streams"].as_array_mut().unwrap().pop();
    assert!(accept(&serde_json::to_vec(&raw).unwrap()).is_ok());
    for (field, value) in [
        ("/codec", json!("pgs")),
        ("/duration_ns", json!(2001000000)),
        ("/duration_ns", Value::Null),
        ("/id", json!(99)),
        ("/index", json!(1)),
        ("/details/text", json!(false)),
        ("/title", json!("x".repeat(257))),
    ] {
        let mut changed = translations(16);
        *changed["streams"][18].pointer_mut(field).unwrap() = value;
        assert!(
            accept(&serde_json::to_vec(&changed).unwrap()).is_err(),
            "{field}"
        );
    }
}

#[tokio::test]
#[ignore = "needs FFmpeg with libx264 and MELETE_TEST_PIERIA"]
async fn compare_generated_matroska_translations() {
    let dir = tempfile::tempdir().unwrap();
    let program = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let text = dir.path().join("sample.srt");
    std::fs::write(&text, "1\n00:00:00,100 --> 00:00:00,700\nSample.\n").unwrap();
    let path = dir.path().join("clip.mkv");
    let mut ff = Command::new("ffmpeg");
    ff.args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=r=24:s=96x64:d=1",
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=48000:cl=stereo:d=1",
        "-i",
    ])
    .arg(text)
    .args([
        "-map", "0:v", "-map", "2:s", "-map", "1:a", "-map", "2:s", "-map", "1:a", "-map", "2:s",
        "-c:v", "libx264", "-c:a", "aac", "-c:s:0", "srt", "-c:s:1", "ass", "-c:s:2", "srt",
    ])
    .args([
        "-metadata:s:a:0",
        "language=eng",
        "-metadata:s:a:1",
        "language=fra",
        "-metadata:s:s:0",
        "language=eng",
        "-metadata:s:s:1",
        "language=spa",
        "-metadata:s:s:2",
        "language=fra",
        "-metadata:s:s:2",
        "title=Signes",
        "-disposition:s:0",
        "0",
        "-disposition:s:1",
        "default",
        "-disposition:s:2",
        "forced",
    ]);
    assert!(ff.arg(&path).status().await.unwrap().success());
    let expected = chapters::reference(Path::new("ffprobe"), &path)
        .await
        .unwrap();
    let found = prefer(Path::new(&program), &path, async {
        panic!("unexpected fallback for interleaved translations")
    })
    .await
    .unwrap();
    assert_eq!(found, expected);
    assert_eq!(found.info.subtitles[2].index, 5);
    assert_eq!(found.info.subtitles[2].title.as_deref(), Some("Signes"));
    assert!(found.info.subtitles[2].forced);
}

#[test]
fn matroska_eligibility_never_authorizes_a_staged_mp4_import() {
    for raw in [report(), bilingual(), translations(16)] {
        let bytes = serde_json::to_vec(&raw).unwrap();
        assert!(accept(&bytes).is_ok());
        assert_eq!(
            accept_for(&bytes, Use::Import).unwrap_err(),
            Failure::Unsupported
        );
    }
}
