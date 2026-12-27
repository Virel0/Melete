use super::*;
use serde_json::json;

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
