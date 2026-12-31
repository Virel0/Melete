use super::*;
use crate::db;

struct Library {
    pool: SqlitePool,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

async fn library() -> Library {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("movies");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', ?);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Dune (2024)', 'Dune', 1);
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (2, 1, 'Show', 'Show', 1);
             INSERT INTO wanted_movies (id, tmdb_id, title, year, monitored, source, added_at, movie_id)
             VALUES (1, 693134, 'Dune', 2024, 1, 'radarr', 0, 1);
             INSERT INTO wanted_series (id, tvdb_id, title, monitored, series_type, source, added_at, series_id)
             VALUES (1, 1, 'Show', 1, 'standard', 'sonarr', 0, 2)",
        )
        .bind(root.to_string_lossy().into_owned())
        .execute(&pool)
        .await
        .unwrap();
    Library {
        pool,
        root,
        _dir: dir,
    }
}

/// Writes a file and records it as scanned, with a probe of `minutes` (none for `None`).
async fn file(
    lib: &Library,
    rel_path: &str,
    episodes: Option<(i64, i64, Option<i64>)>,
    minutes: Option<f64>,
) -> i64 {
    let path = lib.root.join(rel_path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, rel_path.as_bytes()).unwrap();
    let meta = std::fs::metadata(&path).unwrap();
    let modified = meta
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let (movie, series) = if episodes.is_some() {
        (None, Some(2))
    } else {
        (Some(1), None)
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO media_files (library_id, rel_path, size, modified_at, movie_id, series_id,
                 season, episode, episode_end, first_seen_generation, seen_generation)
             VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, 1, 1) RETURNING id",
    )
    .bind(rel_path)
    .bind(meta.len() as i64)
    .bind(modified)
    .bind(movie)
    .bind(series)
    .bind(episodes.map(|e| e.0))
    .bind(episodes.map(|e| e.1))
    .bind(episodes.and_then(|e| e.2))
    .fetch_one(&lib.pool)
    .await
    .unwrap();
    if let Some(minutes) = minutes {
        sqlx::query(
            "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
                 VALUES (?, ?, ?, 0, json_object('duration_seconds', ?))",
        )
        .bind(id)
        .bind(meta.len() as i64)
        .bind(modified)
        .bind(minutes * 60.0)
        .execute(&lib.pool)
        .await
        .unwrap();
    }
    id
}

/// An imported download for the movie that replaces `replaces` and placed `placed`.
async fn imported(lib: &Library, replaces: &[Replaced], placed: &[&str], age: i64) -> i64 {
    let placed: Vec<String> = placed
        .iter()
        .map(|p| lib.root.join(p).to_string_lossy().into_owned())
        .collect();
    sqlx::query_scalar(
            "INSERT INTO downloads (infohash, title, wanted_movie_id, decision, state, added_at,
                 updated_at, replaces, placed)
             VALUES (lower(hex(randomblob(20))), 'x', 1, '{}', 'imported', 0, ?, ?, ?) RETURNING id",
        )
        .bind(unix_now() - age)
        .bind(serde_json::to_string(replaces).unwrap())
        .bind(serde_json::to_string(&placed).unwrap())
        .fetch_one(&lib.pool)
        .await
        .unwrap()
}

async fn message(lib: &Library, id: i64) -> (Option<i64>, Option<String>) {
    sqlx::query_as("SELECT retired_at, message FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(&lib.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn knows_exactly_what_a_release_replaces_or_nothing() {
    let lib = library().await;
    let pool = &lib.pool;
    file(
        &lib,
        "Dune (2024)/Dune.2024.1080p.WEB-DL.mkv",
        None,
        Some(166.0),
    )
    .await;
    let movie = replaced_by(pool, Some(1), None, None, "Dune.2024.2160p.REMUX")
        .await
        .unwrap();
    assert_eq!(movie.len(), 1);
    assert_eq!(movie[0].rel_path, "Dune (2024)/Dune.2024.1080p.WEB-DL.mkv");
    // Two files for one movie: which goes is unclear.
    file(&lib, "Dune (2024)/Dune.2024.720p.mkv", None, None).await;
    assert!(
        replaced_by(pool, Some(1), None, None, "x")
            .await
            .unwrap()
            .is_empty()
    );

    file(&lib, "Show/Show.S01E05.mkv", Some((1, 5, None)), None).await;
    file(&lib, "Show/Show.S01E06.mkv", Some((1, 6, None)), None).await;
    file(&lib, "Show/Show.S01E07E08.mkv", Some((1, 7, Some(8))), None).await;
    let names = |r: Vec<Replaced>| r.into_iter().map(|r| r.rel_path).collect::<Vec<_>>();
    let replaces = |title: &'static str| async move {
        names(
            replaced_by(pool, None, Some(1), Some(1), title)
                .await
                .unwrap(),
        )
    };
    assert_eq!(
        replaces("Show.S01E05.2160p.WEB").await,
        ["Show/Show.S01E05.mkv"]
    );
    assert_eq!(
        replaces("Show.S01E05E06.2160p.WEB").await,
        ["Show/Show.S01E05.mkv", "Show/Show.S01E06.mkv"]
    );
    assert!(
        replaces("Show.S01E07.2160p.WEB").await.is_empty(),
        "E07E08 reaches past it"
    );
    assert!(
        replaces("Show.S01.2160p.WEB").await.is_empty(),
        "season packs replace nothing"
    );
    assert!(
        replaces("Show.S02E05.2160p.WEB").await.is_empty(),
        "another season"
    );
    assert!(
        replaced_by(pool, None, None, None, "x")
            .await
            .unwrap()
            .is_empty(),
        "nothing wanted"
    );
}

#[tokio::test]
async fn trashes_what_a_confirmed_upgrade_replaced() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.2024.1080p.WEB-DL.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2024.2160p.REMUX.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;

    // Not scanned yet: it waits.
    let report = retire(&lib.pool).await.unwrap();
    assert_eq!(
        report,
        RetireReport {
            waiting: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).exists());

    file(&lib, new_path, None, Some(166.5)).await;
    let report = retire(&lib.pool).await.unwrap();
    assert_eq!(
        report,
        RetireReport {
            trashed: 1,
            ..Default::default()
        }
    );
    let trashed = lib
        .root
        .join(TRASH)
        .join(download.to_string())
        .join(old_path);
    assert!(!lib.root.join(old_path).exists() && trashed.exists());
    assert!(lib.root.join(new_path).exists());
    let (retired, message) = message(&lib, download).await;
    assert!(retired.is_some());
    assert_eq!(
        message.as_deref(),
        Some("in the library; the file it replaced in the trash for 30 days")
    );
    let missing: Option<i64> =
        sqlx::query_scalar("SELECT missing_since FROM media_files WHERE rel_path = ?")
            .bind(old_path)
            .fetch_one(&lib.pool)
            .await
            .unwrap();
    assert!(missing.is_some(), "gone from the library at once");
    let listed = list(&lib.pool).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].rel_path.as_str(), listed[0].replaced_by.as_str()),
        (old_path, new_path)
    );
    assert_eq!(listed[0].delete_after, listed[0].trashed_at + KEEP_SECONDS);
    // Done once.
    assert_eq!(retire(&lib.pool).await.unwrap(), RetireReport::default());

    // Put back, then nothing can be put back twice.
    assert_eq!(restore(&lib.pool, listed[0].id).await.unwrap(), Ok(()));
    assert!(lib.root.join(old_path).exists() && !trashed.exists());
    assert_eq!(
        restore(&lib.pool, listed[0].id).await.unwrap(),
        Err(NotRestored::NotInTrash)
    );
    assert!(list(&lib.pool).await.unwrap().is_empty());
}

/// A "2160p" that is a 720p file never takes the place of a real 1080p one; a smaller release
/// grabbed on purpose does.
#[tokio::test]
async fn a_smaller_picture_than_its_name_says_keeps_the_old_file() {
    for (title, new, trashed) in [
        ("Dune.2024.2160p.WEB-DL-GRP", (1280, 720), 0),
        ("Dune.2024.720p.WEB-DL-GRP", (1280, 720), 1),
        ("Dune.2024.2160p.WEB-DL-GRP", (3840, 1600), 1),
        // No better than the old one, but no worse either.
        ("Dune.2024.2160p.WEB-DL-GRP", (1920, 1080), 1),
    ] {
        let lib = library().await;
        let size = async |id: i64, (width, height): (i64, i64)| {
            sqlx::query(
                "UPDATE media_probes SET info = json_set(info, '$.video',
                     json_array(json_object('width', ?, 'height', ?))) WHERE file_id = ?",
            )
            .bind(width)
            .bind(height)
            .bind(id)
            .execute(&lib.pool)
            .await
            .unwrap();
        };
        let old = file(&lib, "Dune (2024)/old.mkv", None, Some(166.0)).await;
        size(old, (1920, 800)).await;
        let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
            .await
            .unwrap();
        let download = imported(&lib, &replaces, &["Dune (2024)/new.mkv"], 0).await;
        sqlx::query("UPDATE downloads SET title = ? WHERE id = ?")
            .bind(title)
            .bind(download)
            .execute(&lib.pool)
            .await
            .unwrap();
        let id = file(&lib, "Dune (2024)/new.mkv", None, Some(166.5)).await;
        size(id, new).await;
        let report = retire(&lib.pool).await.unwrap();
        assert_eq!(
            (report.trashed, report.kept),
            (trashed, 1 - trashed),
            "{title} {new:?}"
        );
        assert_eq!(lib.root.join("Dune (2024)/old.mkv").exists(), trashed == 0);
    }
}

#[tokio::test]
async fn anything_unclear_keeps_the_old_file() {
    let lib = library().await;
    // Another cut: 166 minutes against 190.
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let other_cut = imported(&lib, &replaces, &["Dune (2024)/Dune.Extended.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.Extended.mkv", None, Some(190.0)).await;
    assert_eq!(retire(&lib.pool).await.unwrap().kept, 1);
    assert!(lib.root.join("Dune (2024)/Dune.mkv").exists());
    let (retired, why) = message(&lib, other_cut).await;
    assert!(retired.is_some());
    assert!(why.unwrap().contains("may be another cut"));

    // Changed on disk since the scan.
    let show = |rel: &str| lib.root.join(rel);
    file(&lib, "Show/Show.S01E05.mkv", Some((1, 5, None)), Some(24.0)).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E05.WEB")
        .await
        .unwrap();
    file(
        &lib,
        "Show/Show.S01E05.2160p.mkv",
        Some((1, 5, None)),
        Some(24.0),
    )
    .await;
    std::fs::write(
        show("Show/Show.S01E05.mkv"),
        b"rewritten, longer than before",
    )
    .unwrap();
    let changed = imported(&lib, &replaces, &["Show/Show.S01E05.2160p.mkv"], 0).await;
    retire(&lib.pool).await.unwrap();
    assert!(show("Show/Show.S01E05.mkv").exists());
    assert!(
        message(&lib, changed)
            .await
            .1
            .unwrap()
            .contains("isn't the file that was scanned")
    );

    // A link where the file was is never followed or moved.
    file(&lib, "Show/Show.S01E06.mkv", Some((1, 6, None)), Some(24.0)).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E06.WEB")
        .await
        .unwrap();
    file(
        &lib,
        "Show/Show.S01E06.2160p.mkv",
        Some((1, 6, None)),
        Some(24.0),
    )
    .await;
    let real = lib.root.join("elsewhere.mkv");
    std::fs::rename(show("Show/Show.S01E06.mkv"), &real).unwrap();
    std::os::unix::fs::symlink(&real, show("Show/Show.S01E06.mkv")).unwrap();
    let linked = imported(&lib, &replaces, &["Show/Show.S01E06.2160p.mkv"], 0).await;
    retire(&lib.pool).await.unwrap();
    assert!(real.exists() && show("Show/Show.S01E06.mkv").is_symlink());
    assert!(message(&lib, linked).await.1.unwrap().starts_with("kept "));

    // Never scanned in a week: given up, the old file kept.
    file(&lib, "Show/Show.S01E07.mkv", Some((1, 7, None)), Some(24.0)).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E07.WEB")
        .await
        .unwrap();
    let stale = imported(
        &lib,
        &replaces,
        &["Show/Show.S01E07.2160p.mkv"],
        WAIT_SECONDS + 1,
    )
    .await;
    retire(&lib.pool).await.unwrap();
    assert!(show("Show/Show.S01E07.mkv").exists());
    assert_eq!(
        message(&lib, stale).await.1.as_deref(),
        Some("kept the old file: the new one hasn't shown up in a scan")
    );
    assert!(
        list(&lib.pool).await.unwrap().is_empty(),
        "nothing in the trash"
    );
    assert!(
        !lib.root
            .join(TRASH)
            .join(linked.to_string())
            .join("Show/Show.S01E06.mkv")
            .exists()
    );
}

#[tokio::test]
async fn empties_the_trash_after_30_days_and_only_the_trash() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let download = imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    retire(&lib.pool).await.unwrap();
    assert_eq!(purge(&lib.pool).await.unwrap(), 0, "not yet");
    sqlx::query("UPDATE trashed_files SET trashed_at = trashed_at - ?")
        .bind(KEEP_SECONDS + 1)
        .execute(&lib.pool)
        .await
        .unwrap();
    // A row pointing out of the trash is never acted on.
    sqlx::query(
            "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, replaced_by, trashed_at)
             VALUES (1, 'Dune (2024)/Dune.2160p.mkv', 'Dune (2024)/Dune.2160p.mkv', 1, 'x', 0)",
        )
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(purge(&lib.pool).await.unwrap(), 1);
    let trash = lib.root.join(TRASH);
    assert!(
        !trash.join(download.to_string()).exists(),
        "its folders went with it"
    );
    assert!(lib.root.join("Dune (2024)/Dune.2160p.mkv").exists());
    assert!(
        list(&lib.pool).await.unwrap().len() == 1,
        "the odd row stays listed, untouched"
    );
}

#[tokio::test]
async fn deletes_from_the_trash_now_and_only_from_the_trash() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let download = imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    retire(&lib.pool).await.unwrap();
    let trashed = list(&lib.pool).await.unwrap();
    assert_eq!(trashed.len(), 1);
    // A row pointing out of the trash, at the upgrade itself, is never acted on.
    sqlx::query(
            "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, replaced_by, trashed_at)
             VALUES (1, 'Dune (2024)/Dune.2160p.mkv', 'Dune (2024)/Dune.2160p.mkv', 1, 'x', 0)",
        )
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(delete_now(&lib.pool, Some(999)).await.unwrap(), None);
    // One, by its id, well before its 30 days.
    assert_eq!(
        delete_now(&lib.pool, Some(trashed[0].id)).await.unwrap(),
        Some(Emptied {
            deleted: 1,
            left: 0
        })
    );
    assert!(!lib.root.join(TRASH).join(download.to_string()).exists());
    assert!(lib.root.join("Dune (2024)/Dune.2160p.mkv").exists());
    // Everything: the odd row is left, and so is the file it names.
    assert_eq!(
        delete_now(&lib.pool, None).await.unwrap(),
        Some(Emptied {
            deleted: 0,
            left: 1
        })
    );
    assert!(lib.root.join("Dune (2024)/Dune.2160p.mkv").exists());
    assert_eq!(
        list(&lib.pool).await.unwrap().len(),
        1,
        "the odd row stays listed"
    );
}

#[tokio::test]
async fn emptying_the_trash_leaves_a_file_that_changed_since() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    retire(&lib.pool).await.unwrap();
    let trashed = list(&lib.pool).await.unwrap();
    let path = lib.root.join(&trashed[0].trash_path);
    std::fs::write(&path, b"something else now").unwrap();
    assert_eq!(
        delete_now(&lib.pool, None).await.unwrap(),
        Some(Emptied {
            deleted: 0,
            left: 1
        })
    );
    assert!(
        path.exists(),
        "not the file the trash put there, so it stays"
    );
}

#[tokio::test]
async fn a_loose_movie_file_or_a_second_copy_of_an_episode_stays() {
    let lib = library().await;
    // A movie kept as a loose file: its upgrade becomes a title of its own beside it.
    sqlx::query(
            "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (3, 1, 'Loose.2024.mkv', 'Loose', 1), (4, 1, 'Loose.2024.2160p.mkv', 'Loose', 1)",
        )
        .execute(&lib.pool)
        .await
        .unwrap();
    file(&lib, "Loose.2024.mkv", None, Some(100.0)).await;
    file(&lib, "Loose.2024.2160p.mkv", None, Some(100.0)).await;
    sqlx::query(
        "UPDATE media_files SET movie_id = 3 WHERE rel_path = 'Loose.2024.mkv';
                     UPDATE media_files SET movie_id = 4 WHERE rel_path = 'Loose.2024.2160p.mkv'",
    )
    .execute(&lib.pool)
    .await
    .unwrap();
    let replaces: Vec<Replaced> = sqlx::query_as(
            "SELECT id AS file_id, library_id, rel_path, size, modified_at, season, episode, episode_end
             FROM media_files WHERE rel_path = 'Loose.2024.mkv'",
        )
        .fetch_all(&lib.pool)
        .await
        .unwrap();
    let loose = imported(&lib, &replaces, &["Loose.2024.2160p.mkv"], 0).await;
    retire(&lib.pool).await.unwrap();
    assert!(lib.root.join("Loose.2024.mkv").exists());
    assert!(
        message(&lib, loose)
            .await
            .1
            .unwrap()
            .contains("same title's folder")
    );

    // Two files for one episode (a dub and the original): neither is replaced.
    file(&lib, "Show/Show - 05 [Dub].mkv", Some((1, 5, None)), None).await;
    file(&lib, "Show/Show - 05 [JP].mkv", Some((1, 5, None)), None).await;
    assert!(
        replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E05.WEB")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_new_file_must_be_on_disk_as_scanned() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let download = imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    // Deleted by hand after the scan.
    std::fs::remove_file(lib.root.join("Dune (2024)/Dune.2160p.mkv")).unwrap();
    retire(&lib.pool).await.unwrap();
    assert!(lib.root.join("Dune (2024)/Dune.mkv").exists());
    assert!(
        message(&lib, download)
            .await
            .1
            .unwrap()
            .contains("isn't on disk as it was scanned")
    );
}

#[tokio::test]
async fn a_move_an_earlier_run_finished_is_recorded_not_kept() {
    let lib = library().await;
    let old = "Dune (2024)/Dune.mkv";
    file(&lib, old, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let download = imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    let trashed = lib.root.join(TRASH).join(download.to_string()).join(old);
    std::fs::create_dir_all(trashed.parent().unwrap()).unwrap();
    // Stopped between the link and the unlink.
    std::fs::hard_link(lib.root.join(old), &trashed).unwrap();
    assert_eq!(retire(&lib.pool).await.unwrap().trashed, 1);
    assert!(!lib.root.join(old).exists() && trashed.exists());

    // Moved, then the write was lost and a scan marked the file missing.
    let other = "Show/Show.S01E05.mkv";
    file(&lib, other, Some((1, 5, None)), Some(24.0)).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E05.WEB")
        .await
        .unwrap();
    let second = imported(&lib, &replaces, &["Show/Show.S01E05.2160p.mkv"], 0).await;
    file(
        &lib,
        "Show/Show.S01E05.2160p.mkv",
        Some((1, 5, None)),
        Some(24.0),
    )
    .await;
    let moved = lib.root.join(TRASH).join(second.to_string()).join(other);
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(lib.root.join(other), &moved).unwrap();
    sqlx::query("UPDATE media_files SET missing_since = 1 WHERE rel_path = ?")
        .bind(other)
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(retire(&lib.pool).await.unwrap().trashed, 1);
    assert_eq!(
        list(&lib.pool).await.unwrap().len(),
        2,
        "both recorded, so both purge"
    );
    assert!(
        message(&lib, second)
            .await
            .1
            .unwrap()
            .starts_with("in the library")
    );
}

#[tokio::test]
async fn an_unmounted_share_isnt_taken_for_an_emptied_trash() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    imported(&lib, &replaces, &["Dune (2024)/Dune.2160p.mkv"], 0).await;
    file(&lib, "Dune (2024)/Dune.2160p.mkv", None, Some(166.0)).await;
    retire(&lib.pool).await.unwrap();
    sqlx::query("UPDATE trashed_files SET trashed_at = 0")
        .execute(&lib.pool)
        .await
        .unwrap();
    // The share drops out: its trash folder is gone with it.
    let away = lib.root.with_file_name("unmounted");
    std::fs::rename(&lib.root, &away).unwrap();
    std::fs::create_dir(&lib.root).unwrap();
    assert_eq!(purge(&lib.pool).await.unwrap(), 0);
    assert_eq!(
        list(&lib.pool).await.unwrap().len(),
        1,
        "still waiting to be deleted"
    );
    // A trash entry that isn't what was put there isn't restored.
    std::fs::remove_dir(&lib.root).unwrap();
    std::fs::rename(&away, &lib.root).unwrap();
    let entry = &list(&lib.pool).await.unwrap()[0];
    std::fs::write(lib.root.join(&entry.trash_path), b"something else").unwrap();
    assert!(matches!(
        restore(&lib.pool, entry.id).await.unwrap(),
        Err(NotRestored::Failed(_))
    ));
    assert!(!lib.root.join("Dune (2024)/Dune.mkv").exists());
}

/// Every file below `dir`, by its path below it; none when it doesn't exist.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if std::fs::symlink_metadata(&path).unwrap().is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[tokio::test]
async fn a_new_file_never_probed_keeps_the_old_one_after_a_week() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], WAIT_SECONDS + 1).await;
    // Scanned, but never probed.
    file(&lib, new_path, None, None).await;
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).exists());
    assert_eq!(
        message(&lib, download).await.1.as_deref(),
        Some("kept the old file: the new one hasn't been probed")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

#[tokio::test]
async fn the_old_file_stays_when_ffprobe_cant_tell_both_lengths() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;
    // Probed, but ffprobe failed on it.
    let new_id = file(&lib, new_path, None, None).await;
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, error)
         SELECT id, size, modified_at, 0, 'ffprobe failed' FROM media_files WHERE id = ?",
    )
    .bind(new_id)
    .execute(&lib.pool)
    .await
    .unwrap();
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).exists());
    assert_eq!(
        message(&lib, download).await.1.as_deref(),
        Some("kept Dune (2024)/Dune.mkv: ffprobe couldn't tell both files' lengths")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

#[tokio::test]
async fn a_new_file_that_is_the_old_file_keeps_it() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    // The import put the new file at the old one's name.
    let download = imported(&lib, &replaces, &[old_path], 0).await;
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).exists());
    assert_eq!(
        message(&lib, download).await.1.as_deref(),
        Some("kept Dune (2024)/Dune.mkv: the new file is this file")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

#[tokio::test]
async fn a_replaced_file_whose_path_isnt_plain_is_kept() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let mut replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    // The same file, named through a way up and back down.
    let roundabout = "Dune (2024)/../Dune (2024)/Dune.mkv";
    replaces[0].rel_path = roundabout.into();
    let new_path = "Dune (2024)/Dune.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;
    file(&lib, new_path, None, Some(166.0)).await;
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).exists());
    assert_eq!(
        message(&lib, download).await.1.unwrap(),
        format!("kept {roundabout}: its path isn't a plain one inside the library")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

#[tokio::test]
async fn a_file_changed_since_the_upgrade_was_grabbed_is_kept() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;
    file(&lib, new_path, None, Some(166.0)).await;
    // Rewritten after the grab, and scanned again since.
    let rewritten = b"rewritten after the grab, and longer";
    std::fs::write(lib.root.join(old_path), rewritten).unwrap();
    sqlx::query("UPDATE media_files SET size = ? WHERE rel_path = ?")
        .bind(rewritten.len() as i64)
        .bind(old_path)
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert_eq!(std::fs::read(lib.root.join(old_path)).unwrap(), rewritten);
    assert_eq!(
        message(&lib, download).await.1.as_deref(),
        Some("kept Dune (2024)/Dune.mkv: it changed since the upgrade was grabbed")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

#[tokio::test]
async fn a_move_that_cant_be_recorded_is_put_back() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.mkv";
    file(&lib, old_path, None, Some(166.0)).await;
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;
    file(&lib, new_path, None, Some(166.0)).await;
    sqlx::query(
        "CREATE TRIGGER no_trash_records BEFORE INSERT ON trashed_files
         BEGIN SELECT RAISE(ABORT, 'recording refused for the test'); END",
    )
    .execute(&lib.pool)
    .await
    .unwrap();

    let err = retire(&lib.pool).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("recording refused for the test"),
        "{err:#}"
    );
    assert_eq!(
        std::fs::read(lib.root.join(old_path)).unwrap(),
        old_path.as_bytes(),
        "back where it was"
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
    assert!(list(&lib.pool).await.unwrap().is_empty());
    let missing: Option<i64> =
        sqlx::query_scalar("SELECT missing_since FROM media_files WHERE rel_path = ?")
            .bind(old_path)
            .fetch_one(&lib.pool)
            .await
            .unwrap();
    assert_eq!(missing, None, "still in the library");
    assert_eq!(message(&lib, download).await.0, None, "tried again later");

    // Once recording works again, the next run trashes it.
    sqlx::query("DROP TRIGGER no_trash_records")
        .execute(&lib.pool)
        .await
        .unwrap();
    assert_eq!(retire(&lib.pool).await.unwrap().trashed, 1);
    assert!(!lib.root.join(old_path).exists());
}

#[tokio::test]
async fn an_upgrade_keeps_who_watched_it_and_where_they_were() {
    let lib = library().await;
    let old_path = "Dune (2024)/Dune.2024.1080p.WEB-DL.mkv";
    let old = file(&lib, old_path, None, Some(166.0)).await;
    for (name, position, watched, plays) in [("alice", 0.0, 1, 2), ("bob", 3600.0, 0, 0)] {
        let user = crate::auth::testing::user(&lib.pool, name, false).await;
        sqlx::query(
            "INSERT INTO playback_progress (user_id, file_id, position_seconds, duration_seconds,
                 watched, play_count, updated_at) VALUES (?, ?, ?, 9960, ?, ?, 5)",
        )
        .bind(user.id)
        .bind(old)
        .bind(position)
        .bind(watched)
        .bind(plays)
        .execute(&lib.pool)
        .await
        .unwrap();
    }
    let replaces = replaced_by(&lib.pool, Some(1), None, None, "x")
        .await
        .unwrap();
    let new_path = "Dune (2024)/Dune.2024.2160p.REMUX.mkv";
    imported(&lib, &replaces, &[new_path], 0).await;
    let new = file(&lib, new_path, None, Some(166.5)).await;
    assert_eq!(retire(&lib.pool).await.unwrap().trashed, 1);
    let carried: Vec<(String, f64, i64, i64)> = sqlx::query_as(
        "SELECT u.username, p.position_seconds, p.watched, p.play_count
         FROM playback_progress p JOIN users u ON u.id = p.user_id
         WHERE p.file_id = ? ORDER BY u.username",
    )
    .bind(new)
    .fetch_all(&lib.pool)
    .await
    .unwrap();
    assert_eq!(
        carried,
        [
            ("alice".to_owned(), 0.0, 1, 2),
            ("bob".to_owned(), 3600.0, 0, 0)
        ]
    );
}

#[tokio::test]
async fn removing_a_title_moves_all_its_files_to_the_trash_and_back_again() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(160.0)).await;
    std::fs::create_dir_all(lib.root.join("Dune (2024)/Subs")).unwrap();
    std::fs::write(lib.root.join("Dune (2024)/Subs/en.srt"), b"1\n").unwrap();
    std::fs::write(lib.root.join("Dune (2024)/poster.jpg"), b"art").unwrap();
    // A link is left where it is, never followed.
    let outside = lib._dir.path().join("elsewhere.txt");
    std::fs::write(&outside, b"not the library's").unwrap();
    std::os::unix::fs::symlink(&outside, lib.root.join("Dune (2024)/link.txt")).unwrap();

    let removed = remove_title(&lib.pool, false, 1).await.unwrap().unwrap();
    assert_eq!(removed.files, 3, "the video, its subtitles and its art");
    assert!(!lib.root.join("Dune (2024)/Dune.mkv").exists());
    assert!(outside.exists(), "a link's target is left alone");
    let trashed: Vec<(String, String, String)> =
        sqlx::query_as("SELECT rel_path, trash_path, reason FROM trashed_files ORDER BY rel_path")
            .fetch_all(&lib.pool)
            .await
            .unwrap();
    assert_eq!(trashed.len(), 3);
    for (rel, trash, reason) in &trashed {
        assert_eq!(reason, "removed");
        assert!(trash.starts_with(".melete-trash/removed-") && trash.ends_with(rel.as_str()));
        assert!(lib.root.join(trash).is_file(), "{trash}");
    }
    let (movie_gone, monitored): (bool, i64) = sqlx::query_as(
        "SELECT (SELECT missing_since IS NOT NULL FROM movies WHERE id = 1),
             (SELECT monitored FROM wanted_movies WHERE id = 1)",
    )
    .fetch_one(&lib.pool)
    .await
    .unwrap();
    assert!(movie_gone, "gone from the library");
    assert_eq!(monitored, 0, "and not downloaded again");

    // Each file can be put back, its folder made again.
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM trashed_files")
        .fetch_all(&lib.pool)
        .await
        .unwrap();
    for id in ids {
        restore(&lib.pool, id).await.unwrap().unwrap();
    }
    assert!(lib.root.join("Dune (2024)/Dune.mkv").is_file());
    assert!(lib.root.join("Dune (2024)/Subs/en.srt").is_file());
}

/// Its download no longer says it was brought in already, so it can be asked for again; another
/// title's does.
#[tokio::test]
async fn a_removed_titles_download_doesnt_keep_it_away() {
    let lib = library().await;
    file(&lib, "Dune (2024)/Dune.mkv", None, Some(160.0)).await;
    // The third brought it home too, and its title left the wanted list since.
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, placed,
             added_at, updated_at)
         VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Dune', 1, '{}', 'imported',
                 json_array(?1), 0, 0),
                (2, 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'Other', NULL, '{}', 'imported',
                 '[]', 0, 0),
                (3, 'cccccccccccccccccccccccccccccccccccccccc', 'Dune', NULL, '{}', 'imported',
                 json_array(?1), 0, 0)",
    )
    .bind(lib.root.join("Dune (2024)/Dune.mkv").to_string_lossy())
    .execute(&lib.pool)
    .await
    .unwrap();
    let removed = async || -> Vec<bool> {
        sqlx::query_scalar("SELECT removed_at IS NOT NULL FROM downloads ORDER BY id")
            .fetch_all(&lib.pool)
            .await
            .unwrap()
    };
    let done = remove_title(&lib.pool, false, 1).await.unwrap().unwrap();
    assert_eq!(removed().await, [true, false, true]);
    let kept_here: bool =
        sqlx::query_scalar("SELECT monitored_here FROM wanted_movies WHERE id = 1")
            .fetch_one(&lib.pool)
            .await
            .unwrap();
    assert!(kept_here, "an import from Radarr doesn't monitor it again");
    // Put back, it's here again at once, before any scan.
    for id in done.trashed {
        restore(&lib.pool, id).await.unwrap().unwrap();
    }
    assert_eq!(removed().await, [false, false, false]);
}

#[tokio::test]
async fn nothing_moves_when_a_video_isnt_as_scanned() {
    let lib = library().await;
    file(&lib, "Show/S01E01.mkv", Some((1, 1, None)), None).await;
    file(&lib, "Show/S01E02.mkv", Some((1, 2, None)), None).await;
    std::fs::write(lib.root.join("Show/S01E02.mkv"), b"changed since").unwrap();
    let refused = remove_title(&lib.pool, true, 2).await.unwrap();
    assert!(
        matches!(&refused, Err(NotRemoved::Failed(why)) if why.contains("as it was scanned")),
        "{refused:?}"
    );
    assert!(lib.root.join("Show/S01E01.mkv").is_file(), "nothing moved");
    let trashed: i64 = sqlx::query_scalar("SELECT count(*) FROM trashed_files")
        .fetch_one(&lib.pool)
        .await
        .unwrap();
    assert_eq!(trashed, 0);
    assert_eq!(
        remove_title(&lib.pool, false, 99).await.unwrap(),
        Err(NotRemoved::NotFound)
    );
}

#[tokio::test]
async fn a_compressed_copy_takes_the_files_place_and_row_and_the_file_goes_to_the_trash() {
    let lib = library().await;
    let id = file(&lib, "Dune (2024)/Dune.mp4", None, Some(160.0)).await;
    let user = crate::auth::testing::user(&lib.pool, "u", false).await;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at) VALUES (?, ?, 600, 0, 0, 1)",
    )
    .bind(user.id)
    .bind(id)
    .execute(&lib.pool)
    .await
    .unwrap();
    let copy = lib._dir.path().join("copy.mkv");
    std::fs::write(&copy, b"smaller").unwrap();

    let saved = replace_with_compressed(&lib.pool, id, &copy)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved, "Dune (2024)/Dune.mp4".len() as i64 - 7);
    assert!(
        lib.root.join("Dune (2024)/Dune.mkv").is_file(),
        "the copy, as .mkv"
    );
    assert!(!lib.root.join("Dune (2024)/Dune.mp4").exists());
    assert!(!copy.exists(), "taken from where it was made");
    let (rel, probed): (String, i64) = sqlx::query_as(
        "SELECT rel_path, (SELECT count(*) FROM media_probes WHERE file_id = f.id)
         FROM media_files f WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&lib.pool)
    .await
    .unwrap();
    assert_eq!(
        (rel.as_str(), probed),
        ("Dune (2024)/Dune.mkv", 0),
        "same row, probed again"
    );
    let position: f64 =
        sqlx::query_scalar("SELECT position_seconds FROM playback_progress WHERE file_id = ?")
            .bind(id)
            .fetch_one(&lib.pool)
            .await
            .unwrap();
    assert_eq!(position, 600.0, "where the viewer was stays");
    let (trashed, replaced_by): (i64, String) =
        sqlx::query_as("SELECT id, replaced_by FROM trashed_files")
            .fetch_one(&lib.pool)
            .await
            .unwrap();
    assert_eq!(replaced_by, "Dune (2024)/Dune.mkv");
    restore(&lib.pool, trashed).await.unwrap().unwrap();
    assert!(
        lib.root.join("Dune (2024)/Dune.mp4").is_file(),
        "and it can be put back"
    );
}

#[tokio::test]
async fn a_file_changed_since_its_scan_isnt_replaced_by_a_copy() {
    let lib = library().await;
    let id = file(&lib, "Dune (2024)/Dune.mkv", None, None).await;
    std::fs::write(
        lib.root.join("Dune (2024)/Dune.mkv"),
        b"changed since the scan",
    )
    .unwrap();
    let copy = lib._dir.path().join("copy.mkv");
    std::fs::write(&copy, b"smaller").unwrap();
    let refused = replace_with_compressed(&lib.pool, id, &copy).await.unwrap();
    assert!(refused.unwrap_err().contains("scanned"));
    assert!(lib.root.join("Dune (2024)/Dune.mkv").is_file());
}

#[tokio::test]
async fn a_file_numbered_as_another_episode_since_the_grab_is_kept() {
    let lib = library().await;
    // The upgrade was grabbed for episode 4; since, the series' order made the old file
    // episode 3, and the new file is the new episode 4.
    let old_path = "Show/Show - 16.mkv";
    file(&lib, old_path, Some((2, 4, None)), Some(24.0)).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(2), "Show.S02E04.2160p.WEB")
        .await
        .unwrap();
    assert_eq!(replaces.len(), 1);
    sqlx::query("UPDATE media_files SET episode = 3 WHERE rel_path = ?")
        .bind(old_path)
        .execute(&lib.pool)
        .await
        .unwrap();
    let new_path = "Show/Show - 17.2160p.mkv";
    let download = imported(&lib, &replaces, &[new_path], 0).await;
    file(&lib, new_path, Some((2, 4, None)), Some(24.0)).await;
    assert_eq!(
        retire(&lib.pool).await.unwrap(),
        RetireReport {
            kept: 1,
            ..Default::default()
        }
    );
    assert!(lib.root.join(old_path).is_file());
    assert_eq!(
        message(&lib, download).await.1.as_deref(),
        Some("kept Show/Show - 16.mkv: its episode number changed since the upgrade was grabbed")
    );
    assert!(files_below(&lib.root.join(TRASH)).is_empty());
}

/// Gives a file's probe audio tracks in `languages`.
async fn with_audio(lib: &Library, id: i64, languages: &[&str]) {
    let audio: Vec<serde_json::Value> = languages
        .iter()
        .enumerate()
        .map(|(index, language)| {
            serde_json::json!({ "index": index + 1, "codec": "aac", "profile": null,
                "channels": 2, "channel_layout": null, "language": language, "title": null,
                "default": index == 0 })
        })
        .collect();
    sqlx::query(
        "UPDATE media_probes SET info = json_set(info, '$.video', json('[]'),
             '$.subtitles', json('[]'), '$.audio', json(?)) WHERE file_id = ?",
    )
    .bind(serde_json::to_string(&audio).unwrap())
    .bind(id)
    .execute(&lib.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_release_whose_file_lacks_the_shows_chosen_audio_is_blocklisted_and_replaces_nothing() {
    let lib = library().await;
    sqlx::query("UPDATE wanted_series SET audio_language = 'en' WHERE id = 1")
        .execute(&lib.pool)
        .await
        .unwrap();
    let old_path = "Show/Show.S01E01.2160p.BluRay.REMUX.mkv";
    let old = file(&lib, old_path, Some((1, 1, None)), Some(24.0)).await;
    with_audio(&lib, old, &["jpn"]).await;
    let replaces = replaced_by(&lib.pool, None, Some(1), Some(1), "Show.S01E01.WEB")
        .await
        .unwrap();
    assert_eq!(replaces.len(), 1);
    let title = "[Group] Show - 01 [1080p][Dual Audio]";
    let import = |placed: &'static str| {
        let replaces = serde_json::to_string(&replaces).unwrap();
        let placed = serde_json::to_string(&[lib.root.join(placed)]).unwrap();
        let pool = lib.pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO downloads (infohash, title, wanted_series_id, decision, state,
                     added_at, updated_at, replaces, placed)
                 VALUES (lower(hex(randomblob(20))), ?, 1, '{}', 'imported', 0, ?, ?, ?)
                 RETURNING id",
            )
            .bind(title)
            .bind(unix_now())
            .bind(replaces)
            .bind(placed)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };

    // Counted as English for being dual audio, but its file is Japanese alone.
    let new_path = "Show/[Group] Show - 01 [1080p][Dual Audio].mkv";
    let download = import(new_path).await;
    let new = file(&lib, new_path, Some((1, 1, None)), None).await;
    // Not probed yet: retiring waits for the check, and the check for the probe.
    assert_eq!(check_audio(&lib.pool).await.unwrap(), 0);
    assert_eq!(retire(&lib.pool).await.unwrap(), RetireReport::default());
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
         SELECT id, size, modified_at, 0, json_object('duration_seconds', 1440.0)
         FROM media_files WHERE id = ?",
    )
    .bind(new)
    .execute(&lib.pool)
    .await
    .unwrap();
    with_audio(&lib, new, &["jpn"]).await;
    assert_eq!(check_audio(&lib.pool).await.unwrap(), 1);
    assert!(
        crate::blocklist::blocks(&lib.pool, title, None)
            .await
            .unwrap()
    );
    let (retired, said) = message(&lib, download).await;
    assert!(retired.is_some());
    assert_eq!(
        said.as_deref(),
        Some(
            "kept the old file: Show/[Group] Show - 01 [1080p][Dual Audio].mkv has no en audio \
             (ja), so the release is blocklisted"
        )
    );
    assert_eq!(retire(&lib.pool).await.unwrap(), RetireReport::default());
    assert!(lib.root.join(old_path).exists(), "the old file stays");
    // Checked once.
    assert_eq!(check_audio(&lib.pool).await.unwrap(), 0);

    // One whose file has English replaces the old one as any upgrade does.
    sqlx::query("DELETE FROM blocklist")
        .execute(&lib.pool)
        .await
        .unwrap();
    with_audio(&lib, new, &["jpn", "eng"]).await;
    let download = import(new_path).await;
    assert_eq!(check_audio(&lib.pool).await.unwrap(), 0);
    assert!(
        !crate::blocklist::blocks(&lib.pool, title, None)
            .await
            .unwrap()
    );
    assert_eq!(retire(&lib.pool).await.unwrap().trashed, 1);
    let (retired, _) = message(&lib, download).await;
    assert!(retired.is_some());
}
