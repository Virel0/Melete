use super::*;
use serde_json::json;

mod tracks;

#[test]
fn explicit_selection_and_reference_precedence() {
    let program = Some(PathBuf::from("/usr/bin/pieria"));
    let file = Path::new("a.MP4");
    assert_eq!(select(file, None, false), None);
    assert_eq!(select(file, Some("pieria".into()), false), None);
    assert_eq!(select(file, program.clone(), true), None);
    assert_eq!(select(Path::new("a.avi"), program.clone(), false), None);
    assert_eq!(select(file, program.clone(), false), program);
}

#[test]
fn matroska_needs_a_declared_end_for_both_tracks() {
    let program = Some(PathBuf::from("/usr/bin/pieria"));
    assert_eq!(
        select(Path::new("movie.MKV"), program.clone(), false),
        program
    );
    let raw = json!({"schema":1,"container":"matroska","duration_ns":2021000000,"start_ns":0,
        "bit_rate":512000,"chapters":[],"attachments":[],"tags":{},
        "streams":[
        {"index":0,"id":1,"codec":"h264","default":false,"forced":false,
        "duration_ns":2000000000,"details":{"kind":"video","width":96,"height":64,"frame_rate":[24,1],"average_frame_rate":[24,1],"profile_name":"High","bit_depth":8,"chroma":"yuv420","hdr10_plus":false,"parameter_sets_in_stream_only":false}},
        {"index":1,"id":2,"codec":"flac","default":true,"forced":false,
        "duration_ns":2021000000,"details":{"kind":"audio","channels":2,"sample_rate":48000,"speakers":6,"bit_depth":16}}]});
    let info = library(&serde_json::to_vec(&raw).unwrap(), 129344)
        .unwrap()
        .info;
    assert_eq!(info.duration_seconds, Some(2.0));
    assert_eq!(info.bit_rate, Some(512000));
    for (field, value) in [
        ("/streams/1/duration_ns", Value::Null),
        ("/streams/0/duration_ns", json!(1970000000)),
        ("/streams/0/duration_ns", json!(2000000001)),
        ("/streams/0/duration_ns", json!(2022000000)),
        ("/duration_ns", json!(2030000000)),
        ("/streams/1/details/speakers", json!(1)),
        ("/streams/0/details/hdr10_plus", json!(true)),
        ("/streams/1/forced", json!(true)),
        ("/streams/1/codec", json!("opus")),
        ("/chapters", json!([{"start_ns":0,"end_ns":10}])),
        (
            "/streams",
            json!([raw["streams"][0], raw["streams"][1], raw["streams"][1]]),
        ),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(field).unwrap() = value;
        assert_eq!(
            accept(&serde_json::to_vec(&changed).unwrap()).unwrap_err(),
            Failure::Unsupported,
            "{field}"
        );
    }
}

#[tokio::test]
#[ignore = "needs FFmpeg and MELETE_TEST_PIERIA"]
async fn matroska_audio_tails_match_the_reference() {
    let dir = tempfile::tempdir().unwrap();
    let program = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let path = dir.path().join("movie.mkv");
    for (codec, duration) in [("flac", "1.02"), ("ac3", "1"), ("aac", "1")] {
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=96x64:r=24:d=1",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("sine=r=48000:d={duration}"),
                    "-threads",
                    "1",
                    "-c:v",
                    "libx264",
                    "-ac",
                    "2",
                    "-c:a",
                    codec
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
        let actual = prefer(Path::new(&program), &path, async {
            panic!("unexpected fallback for {codec}")
        })
        .await
        .unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
fn incomplete_and_ambiguous_reports_are_declined() {
    let raw = json!({"schema":1,"container":"flac","duration_ns":2000000000,"start_ns":0,
        "bit_rate":166664,"chapters":[],"attachments":[],"tags":{},
        "streams":[{"index":0,"id":0,"codec":"flac","default":false,"forced":false,
        "language":"eng","title":null,"duration_ns":2000000000,"details":{"kind":"audio","channels":2,"sample_rate":48000,"speakers":6,"bit_depth":16}}]});
    assert!(accept(&serde_json::to_vec(&raw).unwrap()).is_ok());
    for (field, value) in [
        ("/schema", json!(2)),
        ("/start_ns", json!(-1)),
        ("/bit_rate", Value::Null),
        ("/chapters", json!([{"start_ns":0,"end_ns":10}])),
        ("/streams/0/duration_ns", json!(1)),
        ("/streams/0/details/speakers", Value::Null),
        ("/streams/0/details/sample_rate", json!(0)),
        ("/streams/0/codec", json!("aac")),
        ("/streams/0/language", json!("en-US")),
        ("/streams/0/language", json!("en")),
        ("/streams/0/title", json!("Commentary")),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(field).unwrap() = value;
        assert!(
            accept(&serde_json::to_vec(&changed).unwrap()).is_err(),
            "{field}"
        );
    }
}

#[tokio::test]
async fn unavailable_program_preserves_reference_failure() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("clip.mp4");
    std::fs::write(&file, b"invalid").unwrap();
    let fallback = async { Err(ProbeError::Failed("reference".into())) };
    let result = prefer(&dir.path().join("missing"), &file, fallback).await;
    assert!(matches!(result, Err(ProbeError::Failed(s)) if s == "reference"));
}

#[test]
fn require_an_exact_lossless_clock_and_speaker_mask() {
    let mut raw = json!({"schema":1,"container":"mp4","duration_ns":2000000000,"start_ns":0,
        "bit_rate":166664,"chapters":[],"attachments":[],"tags":{},
        "streams":[{"index":0,"id":1,"codec":"alac","default":true,"forced":false,
        "language":"eng","title":null,"duration_ns":2000000000,"details":{"kind":"audio","channels":2,"sample_rate":192000,"encoder_delay":null,"speakers":6,"bit_depth":24}}]});
    for (container, codec) in [("mp4", "alac"), ("flac", "flac")] {
        raw["container"] = json!(container);
        raw["streams"][0]["codec"] = json!(codec);
        let accepted = |v: &Value| accept(&serde_json::to_vec(v).unwrap()).is_ok();
        assert!(accepted(&raw));
        for (field, value) in [
            ("/streams/0/details/speakers", Value::Null),
            ("/streams/0/details/speakers", json!(24)),
            ("/streams/0/details/channels", json!(1)),
            ("/streams/0/details/encoder_delay", json!(12)),
            ("/streams/0/details/bit_depth", json!(32)),
            ("/streams/0/details/sample_rate", json!(768000)),
            ("/streams/0/forced", json!(true)),
            ("/streams/0/duration_ns", json!(1000000000)),
        ] {
            let mut changed = raw.clone();
            *changed.pointer_mut(field).unwrap() = value;
            assert!(!accepted(&changed), "{codec} {field}");
        }
        for ns in [2_000_000_001u64, 2_000_001_000] {
            let mut changed = raw.clone();
            changed["streams"][0]["duration_ns"] = json!(ns);
            changed["duration_ns"] = json!(ns);
            assert!(!accepted(&changed));
        }
    }
}

#[tokio::test]
#[ignore = "needs FFmpeg and MELETE_TEST_PIERIA with ALAC cookie support"]
async fn native_lossless_matches_the_reference() {
    let cli = PathBuf::from(std::env::var_os("MELETE_TEST_PIERIA").unwrap());
    let dir = tempfile::tempdir().unwrap();
    for (name, codec) in [("track.m4a", "alac"), ("track.flac", "flac")] {
        let path = dir.path().join(name);
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=r=96000:d=1",
                    "-ac",
                    "2",
                    "-c:a",
                    codec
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
        let found = prefer(&cli, &path, async {
            panic!("unexpected fallback for {codec}")
        })
        .await
        .unwrap();
        assert_eq!(expected, found);
    }
}

#[test]
fn library_rate_uses_the_length_and_the_rounded_duration() {
    let data = json!({"schema":1,"container":"flac","duration_ns":1020708333,"start_ns":0,
        "bit_rate":141297,"chapters":[],"attachments":[],"tags":{},
        "streams":[{"index":0,"id":0,"codec":"flac","default":false,"forced":false,
        "language":null,"title":null,"duration_ns":1020708333,"details":{"kind":"audio","channels":2,"sample_rate":48000,"speakers":6,"bit_depth":24}}]});
    let bytes = serde_json::to_vec(&data).unwrap();
    assert_eq!(library(&bytes, 18_028).unwrap().info.bit_rate, Some(141298));
    assert!(library(&bytes, 0).is_err());
    assert!(library(&bytes, u64::MAX).is_err());
}

#[tokio::test]
async fn real_library_answers_match_without_invoking_the_fallback() {
    let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("ffmpeg")
        .current_dir(dir.path())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=d=2:r=48000",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "movie.mp4",
            "-map",
            "1:a",
            "-c:a",
            "flac",
            "-ac",
            "2",
            "song.flac",
            "-map",
            "1:a",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "song.m4a",
        ])
        .status()
        .await
        .unwrap();
    assert!(status.success());
    for name in ["movie.mp4", "song.flac", "song.m4a"] {
        let file = dir.path().join(name);
        let expected = chapters::reference(Path::new("ffprobe"), &file)
            .await
            .unwrap();
        let actual = prefer(Path::new(&program), &file, async {
            panic!("unexpected fallback for {name}")
        })
        .await
        .unwrap();
        assert_eq!(actual, expected);
        if name == "movie.mp4" {
            let bytes = source::staged_report(Path::new(&program), &file)
                .await
                .unwrap();
            assert_eq!(accept_for(&bytes, Use::Import).unwrap(), expected);
        }
    }
}

#[tokio::test]
async fn staged_reads_do_not_follow_links() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("file.part");
    let other = dir.path().join("source");
    std::fs::write(&other, b"private").unwrap();
    std::os::unix::fs::symlink(&other, &part).unwrap();
    let missing = dir.path().join("absent");
    assert_eq!(
        source::staged_report(&missing, &part).await,
        Err(Failure::Read)
    );
    assert_eq!(
        source::staged_report(&missing, &other).await,
        Err(Failure::Unavailable)
    );
}
