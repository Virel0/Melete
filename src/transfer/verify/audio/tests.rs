use super::*;
use std::os::unix::fs::symlink;

#[test]
fn only_one_unplaced_main_video() {
    let file = || Staged {
        name: "clip.mkv".into(),
        partial: Some("one.part".into()),
        target: "clip.mkv".into(),
        extra: false,
    };
    assert_eq!(selected(&[file()]), Some(Path::new("one.part")));
    assert!(selected(&[file(), file()]).is_none());
    assert!(
        selected(&[Staged {
            partial: None,
            ..file()
        }])
        .is_none()
    );
    assert!(
        selected(&[Staged {
            extra: true,
            ..file()
        }])
        .is_none()
    );
    assert!(
        selected(&[Staged {
            name: "book.mp3".into(),
            ..file()
        }])
        .is_none()
    );
}

#[test]
fn only_validated_labels_and_times() {
    let mut report = serde_json::json!({"schema":1,"samples_per_channel":3000,"decoded_frames_with_partial_damage":1,"evidence":{"findings":[{"kind":"jump","start_ms":23},{"kind":"dropout","start_ms":9}]}});
    let read = |r: &serde_json::Value| parse(&serde_json::to_vec(r).unwrap());
    let s = read(&report).unwrap();
    assert_eq!(
        (s.first_ms, s.kind, s.damaged),
        (Some(9), Some(Kind::Dropout), 1)
    );
    report["schema"] = 2.into();
    assert!(read(&report).is_none());
    report["schema"] = 1.into();
    report["evidence"]["findings"][0]["kind"] = "private text".into();
    assert!(read(&report).is_none());
    report["evidence"]["findings"] = serde_json::json!([]);
    assert!(read(&report).unwrap().kind.is_none());
    report["samples_per_channel"] = 0.into();
    assert!(read(&report).is_none());
    assert!(parse(b"bad").is_none());
}

#[tokio::test]
async fn reject_links_bad_exits_and_large_reports() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("confidential.part");
    let link = dir.path().join("link");
    let tool = dir.path().join("check");
    std::fs::write(&f, b"fixture").unwrap();
    symlink(&f, &link).unwrap();
    let script = r#"#!/bin/sh
[ "$#" = 4 ] && [ "$1" = audio-check ] && [ "$2" = --duration-ms ] && [ "$3" = 30000 ] && [ "$4" = /proc/self/fd/0 ] || exit 1
[ -z "${HOME:-}" ] && [ "$(/bin/cat "$4")" = fixture ] || exit 1
echo '{"schema":1,"samples_per_channel":20,"decoded_frames_with_partial_damage":0,"evidence":{"findings":[]}}'
"#;
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(inspect(&tool, &f).await.is_some());
    assert!(inspect(&tool, &link).await.is_none());
    assert!(inspect(&tool, dir.path()).await.is_none());
    assert!(inspect(Path::new("relative"), &f).await.is_none());
    for suffix in ["exit 1", "/usr/bin/printf '%140000s' ' '"] {
        let other = dir.path().join(if suffix.starts_with("exit") {
            "exit"
        } else {
            "big"
        });
        std::fs::write(&other, format!("{script}{suffix}\n")).unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(inspect(&other, &f).await.is_none());
    }
}

#[tokio::test]
#[ignore = "requires MELETE_TEST_PIERIA with audio-check and FFmpeg"]
async fn a_loud_generated_start_gives_a_listening_cue() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("video.part");
    let helper = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let made = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=160x90:rate=24:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=r=48000:d=3",
            "-af",
            "volume=12",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-c:a",
            "flac",
            "-f",
            "matroska",
        ])
        .arg(&file)
        .status()
        .await
        .unwrap();
    assert!(made.success());
    let result = inspect(Path::new(&helper), &file).await.unwrap();
    assert_eq!(result.kind, Some(Kind::NearFullScale));
    assert_eq!(result.first_ms, Some(0));
}
