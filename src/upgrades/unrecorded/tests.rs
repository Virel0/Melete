use super::*;

async fn library(pool: &SqlitePool, id: i64, name: &str, root: &Path) {
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, 'movies', ?)")
        .bind(id)
        .bind(name)
        .bind(root.to_string_lossy())
        .execute(pool)
        .await
        .unwrap();
}

fn put(root: &Path, rel: &str, contents: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Every file is old enough by then.
fn soon() -> i64 {
    unix_now() + 60
}

#[test]
fn a_file_goes_back_to_where_the_trash_took_it_from() {
    for (in_trash, was) in [
        ("12/A Film (2001)/a.mkv", "A Film (2001)/a.mkv"),
        ("12/loose.mkv", "loose.mkv"),
        ("removed-1700000000-m12/A Film/a.mkv", "A Film/a.mkv"),
        ("removed-1700000000-s3/A Show/S01/b.mkv", "A Show/S01/b.mkv"),
        ("compressed-1700000000-9/A Film/a.mkv", "A Film/a.mkv"),
        ("found-1700000000-9/odd.exe", "odd.exe"),
        // Not the trash's own folders: kept as they are.
        ("by-hand.mkv", "by-hand.mkv"),
        ("A Film/a.mkv", "A Film/a.mkv"),
        ("removed-soon-m1/a.mkv", "removed-soon-m1/a.mkv"),
        ("removed-1700000000-12/a.mkv", "removed-1700000000-12/a.mkv"),
        ("found-1700000000-x/a.mkv", "found-1700000000-x/a.mkv"),
        ("found-1700000000/a.mkv", "found-1700000000/a.mkv"),
        ("-/a.mkv", "-/a.mkv"),
    ] {
        assert_eq!(came_from(&format!("{TRASH}/{in_trash}")), Some(was));
    }
    assert_eq!(came_from("A Film/a.mkv"), None);
    assert_eq!(came_from(".melete-trash-2/a.mkv"), None);
}

/// A move cut off before it was written down: the file is listed, can be put back, and otherwise
/// goes 30 days after it was found. Nothing else in the library is touched.
#[tokio::test]
async fn a_file_with_no_record_is_listed_put_back_or_deleted_after_30_days() {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    library(&pool, 1, "movies", root).await;
    put(root, "A Film/a.mkv", b"in the library");
    put(root, ".melete-trash/7/Old Film/old.mkv", b"old");
    put(root, ".melete-trash/by-hand.mkv", b"by hand");

    assert_eq!(record_in_place_since(&pool, soon()).await.unwrap(), 2);
    // A second look finds nothing new.
    assert_eq!(record_in_place_since(&pool, soon()).await.unwrap(), 0);
    let mut listed = list(&pool).await.unwrap();
    listed.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let said: Vec<_> = listed
        .iter()
        .map(|t| (t.rel_path.as_str(), t.size, t.reason.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("Old Film/old.mkv", 3, "unrecorded"),
            ("by-hand.mkv", 7, "unrecorded")
        ]
    );
    // The 30 days start now, not when it got there.
    assert!(listed.iter().all(|t| unix_now() - t.trashed_at < 60));
    assert_eq!(purge(&pool).await.unwrap(), 0);

    assert_eq!(restore(&pool, listed[0].id).await.unwrap(), Ok(()));
    assert_eq!(
        std::fs::read(root.join("Old Film/old.mkv")).unwrap(),
        b"old"
    );
    sqlx::query("UPDATE trashed_files SET trashed_at = trashed_at - ? WHERE restored_at IS NULL")
        .bind(KEEP_SECONDS + 1)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(purge(&pool).await.unwrap(), 1);
    assert!(!root.join(".melete-trash/by-hand.mkv").exists());
    assert_eq!(
        std::fs::read(root.join("A Film/a.mkv")).unwrap(),
        b"in the library"
    );
    assert_eq!(record_in_place_since(&pool, soon()).await.unwrap(), 0);
}

/// One moved there lately may be about to be recorded.
#[tokio::test]
async fn a_file_just_moved_there_is_left_alone() {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    library(&pool, 1, "movies", dir.path()).await;
    put(dir.path(), ".melete-trash/7/a.mkv", b"old");
    assert_eq!(record_unrecorded(&pool).await.unwrap(), 0);
    assert!(list(&pool).await.unwrap().is_empty());
}

#[tokio::test]
async fn only_regular_files_without_a_record_are_taken_up() {
    let pool = crate::db::open_in_memory().await;
    let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = dir.path();
    library(&pool, 1, "movies", root).await;
    // The same folder under another name has the same trash.
    library(&pool, 2, "again", root).await;
    // One no longer in the settings is no library's.
    library(&pool, 3, "gone", elsewhere.path()).await;
    sqlx::query("UPDATE libraries SET configured = 0 WHERE id = 3")
        .execute(&pool)
        .await
        .unwrap();
    put(
        elsewhere.path(),
        ".melete-trash/1/a.mkv",
        b"not a library's",
    );
    put(elsewhere.path(), "outside/b.mkv", b"outside");
    put(root, ".melete-trash/1/known.mkv", b"known");
    put(root, ".melete-trash/1/new.mkv", b"new");
    sqlx::query(
        "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, replaced_by, trashed_at)
         VALUES (2, 'known.mkv', '.melete-trash/1/known.mkv', 5, 'x', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let link = |to: &str, at: &str| {
        std::os::unix::fs::symlink(elsewhere.path().join(to), root.join(TRASH).join(at)).unwrap();
    };
    link("outside/b.mkv", "linked.mkv");
    link("outside", "folder");

    assert_eq!(record_in_place_since(&pool, soon()).await.unwrap(), 1);
    let new: Vec<_> = list(&pool)
        .await
        .unwrap()
        .into_iter()
        .filter(|t| t.reason == "unrecorded")
        .map(|t| (t.library_id, t.trash_path))
        .collect();
    assert_eq!(new, [(1, ".melete-trash/1/new.mkv".to_owned())]);
}

/// A trash folder that is itself a link leads somewhere that isn't the library's.
#[tokio::test]
async fn a_linked_trash_folder_is_not_looked_in() {
    let pool = crate::db::open_in_memory().await;
    let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    library(&pool, 1, "movies", dir.path()).await;
    put(elsewhere.path(), "1/a.mkv", b"someone's");
    std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(TRASH)).unwrap();
    assert_eq!(record_in_place_since(&pool, soon()).await.unwrap(), 0);
}
