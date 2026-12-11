use std::path::PathBuf;

use super::*;

/// A movies library in a temporary folder with three films nobody watched, each one file of
/// 1,000 bytes as scanned, in since long ago.
struct Library {
    pool: SqlitePool,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

async fn library() -> Library {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("movies");
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'Movies', 'movies', ?)")
        .bind(root.to_string_lossy().into_owned())
        .execute(&pool)
        .await
        .unwrap();
    for (id, name) in [(1, "Alpha"), (2, "Beta"), (3, "Gamma")] {
        let rel = format!("{name}/{name}.mkv");
        let path = root.join(&rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0_u8; 1000]).unwrap();
        let modified = std::fs::metadata(&path)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        sqlx::query(
            "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (?1, 1, ?2, ?2, 1);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, added_at,
                 movie_id, first_seen_generation, seen_generation)
                 VALUES (?1, 1, ?3, 1000, ?4, 1, ?1, 1, 1)",
        )
        .bind(id)
        .bind(name)
        .bind(&rel)
        .bind(modified)
        .execute(&pool)
        .await
        .unwrap();
    }
    Library {
        pool,
        root,
        _dir: dir,
    }
}

async fn set(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(name)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

/// On, keeping 2,000 bytes free.
async fn turn_on(pool: &SqlitePool) {
    set(pool, SETTING, "on").await;
    set(pool, FREE_SETTING, "0.000002").await;
}

/// A disk with 100 bytes free.
fn low(_: &Path) -> std::io::Result<(u64, Space)> {
    Ok((
        7,
        Space {
            total: 1_000_000,
            free: 100,
        },
    ))
}

/// A disk with plenty free.
fn roomy(_: &Path) -> std::io::Result<(u64, Space)> {
    Ok((
        7,
        Space {
            total: 1_000_000,
            free: 900_000,
        },
    ))
}

/// A disk that can't be measured.
fn unmeasurable(_: &Path) -> std::io::Result<(u64, Space)> {
    Err(std::io::Error::other("no answer"))
}

async fn logged(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM make_room_auto_actions")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn all_there(lib: &Library) -> bool {
    ["Alpha", "Beta", "Gamma"]
        .iter()
        .all(|n| lib.root.join(format!("{n}/{n}.mkv")).is_file())
}

/// Gamma's copy made a large H.264 one: 20 GB for two hours, as its row and probe say.
async fn gamma_compresses(pool: &SqlitePool) {
    sqlx::raw_sql(
        "UPDATE media_files SET size = 20000000000 WHERE id = 3;
         INSERT INTO media_probes (file_id, size, modified_at, info, probed_at) VALUES
             (3, 20000000000, 1,
              '{\"duration_seconds\": 7200, \"video\": [{\"codec\": \"h264\"}]}', 1);",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn with_the_setting_off_nothing_is_ever_touched() {
    let lib = library().await;
    // Off by default, even with a level set.
    set(&lib.pool, FREE_SETTING, "0.000002").await;
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    // Turned off.
    set(&lib.pool, SETTING, "off").await;
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    // On, but with no level, or a level that isn't a positive number.
    set(&lib.pool, SETTING, "on").await;
    for level in ["0", "-5", "lots", "NaN", "inf"] {
        set(&lib.pool, FREE_SETTING, level).await;
        assert_eq!(tick(&lib.pool, low).await.unwrap(), [], "{level:?}");
    }
    sqlx::query("DELETE FROM settings WHERE name = ?")
        .bind(FREE_SETTING)
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    assert!(all_there(&lib));
    assert_eq!(logged(&lib.pool).await, 0);
}

#[tokio::test]
async fn a_disk_with_room_or_one_that_cant_be_measured_is_left_alone() {
    let lib = library().await;
    turn_on(&lib.pool).await;
    assert_eq!(tick(&lib.pool, roomy).await.unwrap(), []);
    assert_eq!(tick(&lib.pool, unmeasurable).await.unwrap(), []);
    assert!(all_there(&lib));
    assert_eq!(logged(&lib.pool).await, 0);
}

#[tokio::test]
async fn below_the_level_it_moves_only_whats_needed_to_the_trash_and_can_undo_it() {
    let lib = library().await;
    turn_on(&lib.pool).await;
    // 1,900 bytes short: two of the 1,000-byte films.
    let done = tick(&lib.pool, low).await.unwrap();
    let what: Vec<(&str, Action, i64)> = done
        .iter()
        .map(|d| (d.title.as_str(), d.action, d.saves))
        .collect();
    assert_eq!(
        what,
        [
            ("Alpha", Action::Delete, 1000),
            ("Beta", Action::Delete, 1000)
        ]
    );
    assert!(!lib.root.join("Alpha/Alpha.mkv").exists());
    assert!(!lib.root.join("Beta/Beta.mkv").exists());
    assert!(lib.root.join("Gamma/Gamma.mkv").is_file());
    // Into the trash, never deleted.
    let trashed: Vec<String> = sqlx::query_scalar(
        "SELECT trash_path FROM trashed_files WHERE deleted_at IS NULL ORDER BY id",
    )
    .fetch_all(&lib.pool)
    .await
    .unwrap();
    assert_eq!(trashed.len(), 2);
    for path in &trashed {
        assert!(path.starts_with(".melete-trash/"), "{path}");
        assert!(lib.root.join(path).is_file(), "{path}");
    }
    // The trash counts as space on its way back: the disk still reads 100 free, but nothing
    // more goes.
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    assert_eq!(logged(&lib.pool).await, 2);

    // Undone: the files are back where they were.
    assert_eq!(
        undo(&lib.pool, done[0].id).await.unwrap(),
        Ok(Undone {
            restored: 1,
            called_off: 0
        })
    );
    assert!(lib.root.join("Alpha/Alpha.mkv").is_file());
    assert_eq!(
        undo(&lib.pool, done[0].id).await.unwrap(),
        Err(NotUndone::AlreadyUndone)
    );
    assert_eq!(undo(&lib.pool, 99).await.unwrap(), Err(NotUndone::NotFound));
    let listed = acted(&lib.pool).await.unwrap();
    let states: Vec<(&str, bool)> = listed
        .iter()
        .map(|a| (a.title.as_str(), a.undone_at.is_some()))
        .collect();
    assert_eq!(states, [("Beta", false), ("Alpha", true)]);
}

#[tokio::test]
async fn it_never_acts_on_more_titles_a_day_than_the_cap() {
    let lib = library().await;
    turn_on(&lib.pool).await;
    set(&lib.pool, FREE_SETTING, "1").await;
    set(&lib.pool, DAILY_SETTING, "1").await;
    assert_eq!(tick(&lib.pool, low).await.unwrap().len(), 1);
    // Still short by far, but the day's one title is done; undoing it doesn't give it back.
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    let first: i64 = sqlx::query_scalar("SELECT id FROM make_room_auto_actions")
        .fetch_one(&lib.pool)
        .await
        .unwrap();
    undo(&lib.pool, first).await.unwrap().unwrap();
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    // A day later it may act again.
    sqlx::query("UPDATE make_room_auto_actions SET acted_at = acted_at - 86401")
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(tick(&lib.pool, low).await.unwrap().len(), 1);
    // A cap of 0 stops it; more than the most allowed is held to it.
    sqlx::query("UPDATE make_room_auto_actions SET acted_at = acted_at - 86401")
        .execute(&lib.pool)
        .await
        .unwrap();
    set(&lib.pool, DAILY_SETTING, "0").await;
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    set(&lib.pool, DAILY_SETTING, "500").await;
    assert_eq!(limits(&lib.pool).await.unwrap().unwrap().daily, MOST_DAILY);
}

#[tokio::test]
async fn compressing_is_chosen_over_deleting_and_can_be_called_off() {
    let lib = library().await;
    turn_on(&lib.pool).await;
    gamma_compresses(&lib.pool).await;
    let done = tick(&lib.pool, low).await.unwrap();
    let what: Vec<(&str, Action)> = done.iter().map(|d| (d.title.as_str(), d.action)).collect();
    // Gamma first (its large copy scores highest), compressed rather than deleted; the 10 GB
    // that's expected to free covers the shortfall, so nothing else is touched.
    assert_eq!(what, [("Gamma", Action::Compress)]);
    assert!(all_there(&lib));
    // Under way, it counts as on its way back.
    assert_eq!(tick(&lib.pool, low).await.unwrap(), []);
    // Called off while it's still waiting.
    assert_eq!(
        undo(&lib.pool, done[0].id).await.unwrap(),
        Ok(Undone {
            restored: 0,
            called_off: 1
        })
    );
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM compressions")
        .fetch_one(&lib.pool)
        .await
        .unwrap();
    assert_eq!(waiting, 0);
}

#[tokio::test]
async fn a_compression_under_way_isnt_called_off() {
    let lib = library().await;
    turn_on(&lib.pool).await;
    gamma_compresses(&lib.pool).await;
    let done = tick(&lib.pool, low).await.unwrap();
    sqlx::query("UPDATE compressions SET state = 'running'")
        .execute(&lib.pool)
        .await
        .unwrap();
    let refused = undo(&lib.pool, done[0].id).await.unwrap();
    assert!(
        matches!(&refused, Err(NotUndone::Failed(why)) if why.contains("under way")),
        "{refused:?}"
    );
    let running: i64 = sqlx::query_scalar("SELECT count(*) FROM compressions")
        .fetch_one(&lib.pool)
        .await
        .unwrap();
    assert_eq!(running, 1);
}

fn suggestion(action: Action, options: &[Action]) -> Suggestion {
    Suggestion {
        library_id: 1,
        kind: "movie",
        id: 1,
        title: "Film".into(),
        year: None,
        anime: false,
        size: 10,
        action,
        saves: 10,
        score: 50,
        reasons: Vec::new(),
        options: options
            .iter()
            .map(|&action| Choice { action, saves: 5 })
            .collect(),
    }
}

#[test]
fn compressing_and_swapping_come_before_deleting_and_only_whats_suggested_is_deleted() {
    let pick = |s: &Suggestion, downloads| choose(s, downloads).map(|c| c.action);
    let all = suggestion(
        Action::Delete,
        &[Action::Delete, Action::Swap, Action::Compress],
    );
    assert_eq!(pick(&all, true), Some(Action::Compress));
    let swap_or_delete = suggestion(Action::Delete, &[Action::Delete, Action::Swap]);
    assert_eq!(pick(&swap_or_delete, true), Some(Action::Swap));
    // Swaps search and grab only while downloads are on.
    assert_eq!(pick(&swap_or_delete, false), Some(Action::Delete));
    // A title suggested for swapping, worth keeping, is never deleted instead.
    let kept = suggestion(Action::Swap, &[Action::Swap, Action::Delete]);
    assert_eq!(pick(&kept, false), None);
}

#[test]
fn the_alert_lists_each_title_what_was_done_and_how_to_undo_it() {
    let done = [
        Done {
            id: 1,
            library: "Movies".into(),
            title: "Alpha (2001)".into(),
            action: Action::Delete,
            saves: 8_000_000_000,
        },
        Done {
            id: 2,
            library: "Movies".into(),
            title: "Gamma".into(),
            action: Action::Compress,
            saves: 4_000_000_000,
        },
    ];
    let said = alert(&done);
    assert_eq!(said.title, "Make room acted on 2 titles to free space");
    assert!(
        said.message
            .contains("Alpha (2001) (Movies): moved to the trash, about 8.0 GB"),
        "{}",
        said.message
    );
    assert!(
        said.message
            .contains("Gamma (Movies): to be compressed, about 4.0 GB")
    );
    assert!(said.message.contains("Undo"));
    assert!(said.message.contains("30 days"));
}
