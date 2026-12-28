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
    let read = |r: &serde_json::Value| parse(&serde_json::to_vec(r).unwrap(), 0);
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
    assert!(parse(b"bad", 0).is_none());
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
[ "$#" = 6 ] && [ "$1" = audio-check ] && [ "$2" = --start-ms ] && [ "$4" = --duration-ms ] && [ "$5" = 30000 ] && [ "$6" = /proc/self/fd/0 ] || exit 1
[ -z "${HOME:-}" ] && [ "$(/bin/cat "$6")" = fixture ] || exit 1
printf '{"schema":1,"samples_per_channel":20,"decoded_frames_with_partial_damage":0,"evidence":{"findings":[{"kind":"jump","start_ms":%s}]}}' "$3"
"#;
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let deadline = || tokio::time::Instant::now() + Duration::from_secs(5);
    assert_eq!(
        sample(&tool, &f, Some(120.), deadline()).await.as_deref(),
        Some(
            "00:00:00.000 (sudden change), 00:00:45.000 (sudden change), 00:01:30.000 (sudden change)"
        )
    );
    assert!(
        sample(&tool, &f, None, tokio::time::Instant::now())
            .await
            .is_none()
    );
    assert!(sample(&tool, &link, None, deadline()).await.is_none());
    assert!(sample(&tool, dir.path(), None, deadline()).await.is_none());
    assert!(
        sample(Path::new("relative"), &f, None, deadline())
            .await
            .is_none()
    );
    for suffix in ["exit 1", "/usr/bin/printf '%140000s' ' '"] {
        let other = dir.path().join(if suffix.starts_with("exit") {
            "exit"
        } else {
            "big"
        });
        std::fs::write(&other, format!("{script}{suffix}\n")).unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(sample(&other, &f, None, deadline()).await.is_none());
    }
}

#[tokio::test]
#[ignore = "requires MELETE_TEST_PIERIA with audio-check and FFmpeg"]
async fn a_loud_generated_start_gives_a_listening_cue() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("video.part");
    let helper = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    generated(&file, 3, "volume=12").await;
    let result = inspect(Path::new(&helper), &open(&file).await.unwrap(), 0)
        .await
        .unwrap();
    assert_eq!(result.kind, Some(Kind::NearFullScale));
    assert_eq!(result.first_ms, Some(0));
}

#[test]
fn starts_respect_the_measured_runtime_and_do_not_overlap() {
    for seconds in [
        None,
        Some(59.999),
        Some(f64::NAN),
        Some(f64::INFINITY),
        Some(86_401.),
    ] {
        assert_eq!(starts(seconds), vec![0]);
    }
    assert_eq!(starts(Some(60.)), vec![0, 30_000]);
    assert_eq!(starts(Some(90.)), vec![0, 30_000, 60_000]);
    assert_eq!(starts(Some(7200.)), vec![0, 3_585_000, 6_480_000]);
}

#[test]
fn later_samples_use_absolute_times_and_prefer_the_drop_to_a_loud_peak() {
    let mut report = serde_json::json!({"schema":1,"samples_per_channel":3000,"decoded_frames_with_partial_damage":0,"evidence":{"findings":[{"kind":"near_full_scale","start_ms":60000},{"kind":"dropout","start_ms":63042}]}});
    let read = |r: &serde_json::Value| parse(&serde_json::to_vec(r).unwrap(), 60_000);
    assert_eq!(
        read(&report).unwrap().cue(60_000).as_deref(),
        Some("00:01:03.042 (possible dropout)")
    );
    for bad in [59_999, 90_000, u64::MAX] {
        report["evidence"]["findings"][1]["start_ms"] = bad.into();
        assert!(read(&report).is_none());
    }
    report["evidence"]["findings"] = serde_json::json!([]);
    assert_eq!(read(&report).unwrap().cue(60_000), None);
    report["decoded_frames_with_partial_damage"] = 1.into();
    assert_eq!(
        read(&report).unwrap().cue(60_000).as_deref(),
        Some("decoder damage near 00:01:00.000")
    );
}

async fn generated(file: &Path, seconds: u32, volume: &str) {
    let made = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color=size=64x48:rate=1:d={seconds}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=r=48000:d={seconds}"),
            "-af",
            volume,
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-c:a",
            "flac",
            "-f",
            "matroska",
        ])
        .arg(file)
        .status()
        .await
        .unwrap();
    assert!(made.success());
}

#[tokio::test]
#[ignore = "requires MELETE_TEST_PIERIA with audio-check and FFmpeg"]
async fn a_peak_at_forty_seconds_survives_a_quiet_opening() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("video.part");
    let helper = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    generated(&file, 90, "volume=12:enable='between(t,40,41)'").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let result = sample(Path::new(&helper), &file, Some(90.), deadline).await;
    // Depending on frame boundaries the helper can prefer the abrupt return
    // to normal volume over a loud peak during the boosted second.
    let cue = result.unwrap();
    assert!(
        cue.starts_with("00:00:40.") || cue.starts_with("00:00:41."),
        "{cue}"
    );
    assert!(
        cue.ends_with("(sudden change)") || cue.ends_with("(loud peak)"),
        "{cue}"
    );
    assert!(!cue.contains(','));
}
