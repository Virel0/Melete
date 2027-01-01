use super::*;
use std::os::unix::fs::PermissionsExt;

/// A library of one film, its file the probing tests' clip.
async fn library(dir: &Path) -> (SqlitePool, PathBuf) {
    let pool = crate::db::open_in_memory().await;
    let clip = testing::make_clip(dir);
    let size = std::fs::metadata(&clip).unwrap().len() as i64;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', ?)")
        .bind(dir.to_string_lossy().into_owned())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
         VALUES (1, 1, 'clip', 'Clip', 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (1, 1, ?, ?, 7, 1, 1, 1)",
    )
    .bind(clip.file_name().unwrap().to_string_lossy().into_owned())
    .bind(size)
    .execute(&pool)
    .await
    .unwrap();
    (pool, clip)
}

async fn turn_on(pool: &SqlitePool) {
    sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, 'on', 0)")
        .bind(SETTING)
        .execute(pool)
        .await
        .unwrap();
}

/// A stand-in that says its version, and answers every file with `exit`.
fn stand_in(dir: &Path, version: &str, exit: i32) -> PathBuf {
    let path = dir.join(format!("pieria-{version}-{exit}"));
    let said = format!("[ \"$1\" = --version ] && echo 'pieria {version}' && exit 0");
    script(&path, &format!("#!/bin/sh\n{said}\nexit {exit}\n"));
    path
}

/// Writes a program to start at once. `cp` writes it, so that no program another test starts
/// meanwhile holds it open for writing, which would keep it from starting.
fn script(path: &Path, text: &str) {
    let draft = path.with_extension("draft");
    std::fs::write(&draft, text).unwrap();
    let copied = std::process::Command::new("cp")
        .args([&draft, path])
        .status();
    assert!(copied.unwrap().success());
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

async fn stored(pool: &SqlitePool) -> Vec<(String, String, String, String)> {
    sqlx::query_as("SELECT pieria, outcome, media, found FROM pieria_checks")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn off_by_default_and_then_nothing_is_even_started() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, _) = library(dir.path()).await;
    let missing = Path::new("/nonexistent/pieria");
    let ffprobe = Path::new("ffprobe");
    assert_eq!(run(&pool, ffprobe, missing).await.unwrap(), None);
    assert!(stored(&pool).await.is_empty());

    turn_on(&pool).await;
    let why = run(&pool, ffprobe, missing).await.unwrap_err();
    assert!(format!("{why:#}").contains("starting /nonexistent/pieria"));
    assert!(stored(&pool).await.is_empty());
}

#[tokio::test]
async fn another_program_is_not_taken_for_pieria() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, _) = library(dir.path()).await;
    turn_on(&pool).await;
    let why = run(&pool, Path::new("ffprobe"), Path::new("/bin/echo"))
        .await
        .unwrap_err();
    assert!(format!("{why:#}").contains("isn't Pieria"), "{why:#}");
}

#[tokio::test]
async fn each_file_is_compared_once_per_version_and_no_probe_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, clip) = library(dir.path()).await;
    turn_on(&pool).await;
    let before = std::fs::read(&clip).unwrap();
    let ffprobe = Path::new("ffprobe");
    let tools = tempfile::tempdir().unwrap();
    let first = stand_in(tools.path(), "1.0.0", 4);
    let refused = Report {
        refused: 1,
        ..Report::default()
    };
    assert_eq!(run(&pool, ffprobe, &first).await.unwrap().unwrap(), refused);
    let kept = stored(&pool).await;
    let [(pieria, outcome, media, found)] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    assert_eq!(
        (pieria.as_str(), outcome.as_str(), found.as_str()),
        ("pieria 1.0.0", "refused", "Unsupported")
    );
    assert!(media.starts_with("matroska "), "{media}");
    assert_eq!(run(&pool, ffprobe, &first).await.unwrap(), None, "once");

    // Another Pieria, or a changed file, is compared afresh.
    let second = stand_in(tools.path(), "2.0.0", 4);
    assert!(run(&pool, ffprobe, &second).await.unwrap().is_some());
    sqlx::query("UPDATE media_files SET modified_at = 8")
        .execute(&pool)
        .await
        .unwrap();
    assert!(run(&pool, ffprobe, &second).await.unwrap().is_some());
    assert_eq!(stored(&pool).await.len(), 1);

    // The file and what's known of it are as they were.
    let probes: i64 = sqlx::query_scalar("SELECT count(*) FROM media_probes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(probes, 0);
    assert_eq!(std::fs::read(&clip).unwrap(), before);
}

#[tokio::test]
async fn a_file_that_is_gone_or_was_not_read_waits_for_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, clip) = library(dir.path()).await;
    turn_on(&pool).await;
    let tools = tempfile::tempdir().unwrap();
    let ffprobe = Path::new("ffprobe");
    let later = Report {
        later: 1,
        ..Report::default()
    };
    // Exit 3 is Pieria's "couldn't read the file".
    let unread = stand_in(tools.path(), "1.0.0", 3);
    assert_eq!(run(&pool, ffprobe, &unread).await.unwrap().unwrap(), later);
    std::fs::remove_file(clip).unwrap();
    let refusing = stand_in(tools.path(), "1.0.0", 4);
    assert_eq!(
        run(&pool, ffprobe, &refusing).await.unwrap().unwrap(),
        later
    );
    assert!(stored(&pool).await.is_empty());
}

#[tokio::test]
async fn a_slow_first_answer_is_asked_for_once_more() {
    let dir = tempfile::tempdir().unwrap();
    let clip = testing::make_clip(dir.path());
    let program = dir.path().join("slow-once");
    let asked = dir.path().join("asked");
    let text = format!(
        "#!/bin/sh\n[ -e '{0}' ] && exit 4\n: > '{0}'\nexec /bin/sleep 30\n",
        asked.display()
    );
    script(&program, &text);
    let before = stamp(&clip).await.unwrap();
    let answer = patient(&program, &clip, before, Duration::from_secs(3)).await;
    assert!(matches!(answer, Err(Failure::Unsupported)), "{answer:?}");
}

#[tokio::test]
async fn a_file_changed_while_waiting_is_not_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let clip = testing::make_clip(dir.path());
    let before = stamp(&clip).await.unwrap();
    let program = dir.path().join("slow");
    let text = format!(
        "#!/bin/sh\necho more >> '{}'\nexec /bin/sleep 30\n",
        clip.display()
    );
    script(&program, &text);
    let answer = patient(&program, &clip, before, Duration::from_secs(3)).await;
    assert!(matches!(answer, Err(Failure::Read)), "{answer:?}");
    let once = std::fs::metadata(&clip).unwrap().len();
    assert_eq!(once, before.0 + 5, "asked a second time");
}

#[tokio::test]
async fn a_file_changed_while_it_was_read_waits_for_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, clip) = library(dir.path()).await;
    turn_on(&pool).await;
    let tools = tempfile::tempdir().unwrap();
    let program = tools.path().join("changes-it");
    let text = format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'pieria 1.0.0' && exit 0\necho more >> '{}'\nexit 4\n",
        clip.display()
    );
    script(&program, &text);
    let report = run(&pool, Path::new("ffprobe"), &program).await.unwrap();
    assert_eq!(
        report.unwrap(),
        Report {
            later: 1,
            ..Report::default()
        }
    );
    assert!(stored(&pool).await.is_empty());
}

#[tokio::test]
async fn the_totals_leave_out_files_gone_or_changed_since() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, _) = library(dir.path()).await;
    turn_on(&pool).await;
    let tools = tempfile::tempdir().unwrap();
    let pieria = stand_in(tools.path(), "1.0.0", 4);
    run(&pool, Path::new("ffprobe"), &pieria).await.unwrap();
    let totals = async || totals_of(&pool, "pieria 1.0.0").await.unwrap();
    assert_eq!(totals().await, (1, 0, 0, 1));
    for change in [
        "UPDATE media_files SET modified_at = 8",
        "UPDATE media_files SET modified_at = 7, missing_since = 1",
    ] {
        sqlx::query(change).execute(&pool).await.unwrap();
        assert_eq!(totals().await, (0, 0, 0, 0), "{change}");
    }
}

#[tokio::test]
async fn a_file_ffprobe_cannot_read_has_nothing_to_compare() {
    let dir = tempfile::tempdir().unwrap();
    let (pool, clip) = library(dir.path()).await;
    turn_on(&pool).await;
    std::fs::write(&clip, b"not a video").unwrap();
    let tools = tempfile::tempdir().unwrap();
    let pieria = stand_in(tools.path(), "1.0.0", 4);
    let report = run(&pool, Path::new("ffprobe"), &pieria).await.unwrap();
    assert_eq!(report, Some(Report::default()));
    assert_eq!(stored(&pool).await[0].1, "unread");
}

#[test]
fn the_log_gets_technical_values_and_never_a_title_or_language() {
    let clip = |layout: &str, title: &str, language: &str, seconds: f64| Probed {
        info: serde_json::from_value(serde_json::json!({
            "container": "matroska,webm", "duration_seconds": seconds, "bit_rate": 1,
            "video": [],
            "audio": [{"index": 0, "codec": "ac3", "profile": null, "channels": 6,
                "channel_layout": layout, "language": language, "title": title, "default": true}],
            "subtitles": []
        }))
        .unwrap(),
        chapters: Some(Vec::new()),
    };
    let a = clip("5.1(side)", "private one", "eng", 2.5);
    let b = clip("5.1", "private two", "fre", 2.0);
    let fields = differences(&a, &b).unwrap();
    assert_eq!(
        kinds(&fields),
        "audio.channel_layout audio.language audio.title duration_seconds"
    );
    assert_eq!(
        values(&a, &b, &fields),
        "audio[0].channel_layout \"5.1(side)\" / \"5.1\", duration_seconds 2.5 / 2.0"
    );
    assert_eq!(media(&a.info), "matroska ac3");
}

/// The Pieria in Melete's image, on a real clip.
#[tokio::test]
async fn a_real_pieria_is_compared() {
    let Some(program) = std::env::var_os("MELETE_TEST_PIERIA") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (pool, _) = library(dir.path()).await;
    turn_on(&pool).await;
    let report = run(&pool, Path::new("ffprobe"), Path::new(&program))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (report.refused, report.later),
        (0, 0),
        "{:?}",
        stored(&pool).await
    );
    assert_eq!(report.matched + report.differed, 1);
}
