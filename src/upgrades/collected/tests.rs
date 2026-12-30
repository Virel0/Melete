use super::*;

/// A comics library holding "Berserk/Volume 02.cbz", whose pages say it has chapters 9 to 11 and
/// a two-page preview of 12, and chapters 9 to 12 which downloads 9 to 12 placed.
struct Fixture {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn here(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.at("Berserk"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    async fn run(&self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

const PAGES: i64 = 20;

/// Adds an edition of `work` at `rel`, as a scan of the file there would.
async fn scanned(f: &Fixture, id: i64, work: i64, rel: &str) {
    std::fs::write(f.at(rel), format!("the file {rel}")).unwrap();
    let found = std::fs::metadata(f.at(rel)).unwrap();
    let modified = std::os::unix::fs::MetadataExt::mtime(&found);
    sqlx::query(
        "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, pages)
         VALUES (?, 1, ?, 'cbz', ?, ?, 1, 1, 1, ?, 'Berserk', ?)",
    )
    .bind(id)
    .bind(rel)
    .bind(i64::try_from(found.len()).unwrap())
    .bind(modified)
    .bind(work)
    .bind(PAGES)
    .execute(&f.pool)
    .await
    .unwrap();
}

/// Gives edition `id` `count` pages of chapter `chapter`, named as a digital volume's are.
async fn pages(f: &Fixture, id: i64, chapter: i64, count: i64) {
    for page in 0..count {
        sqlx::query(
            "INSERT INTO book_pages (edition_id, number, name, chapter) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(chapter * 100 + page)
        .bind(format!("Berserk v02 c{chapter:03} - p{page:03}.jpg"))
        .bind(chapter.to_string())
        .execute(&f.pool)
        .await
        .unwrap();
    }
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Berserk")).unwrap();
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'comics', 'comics', ?)")
        .bind(dir.path().to_string_lossy())
        .execute(&pool)
        .await
        .unwrap();
    let f = Fixture { pool, dir };
    f.run(
        "INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at,
             chapters_from, trash_collected)
             VALUES (7, 'Berserk', 'berserk', 1, 1, 'all', 1, 0, 9, 1);
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (2, 'berserk2', 'Berserk 2', 1, '2', 2);",
    )
    .await;
    scanned(&f, 2, 2, "Berserk/Volume 02.cbz").await;
    for chapter in 9..=11 {
        pages(&f, 2, chapter, 18).await;
    }
    pages(&f, 2, 12, 2).await;
    for chapter in 9..=12 {
        f.run(&format!(
            "INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
                 VALUES ({chapter}, 'berserkc{chapter}', 'Berserk c{chapter}', 1, 'c{chapter}',
                     {chapter});
             INSERT INTO downloads (id, infohash, title, wanted_comic_id, decision, state,
                     added_at, updated_at)
                 VALUES ({chapter}, lower(hex(randomblob(20))), 'Berserk c{chapter}', 7, '{{}}',
                     'imported', 0, 0);"
        ))
        .await;
        let rel = format!("Berserk/Chapter {chapter:03}.cbz");
        scanned(&f, chapter, chapter, &rel).await;
        crate::transfer::record_placed(&f.pool, chapter, &f.at(&rel))
            .await
            .unwrap();
    }
    f
}

const ALL: [&str; 5] = [
    "Chapter 009.cbz",
    "Chapter 010.cbz",
    "Chapter 011.cbz",
    "Chapter 012.cbz",
    "Volume 02.cbz",
];

#[tokio::test]
async fn chapters_a_volume_holds_go_to_the_trash_and_a_previewed_one_stays() {
    let f = fixture().await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 3);
    assert_eq!(f.here(), ["Chapter 012.cbz", "Volume 02.cbz"]);
    assert!(f.at(".melete-trash/9/Berserk/Chapter 009.cbz").exists());
    let kept: Vec<(String, String)> =
        sqlx::query_as("SELECT reason, replaced_by FROM trashed_files")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    let one = ("upgrade".to_owned(), "Berserk/Volume 02.cbz".to_owned());
    assert_eq!(kept, vec![one; 3]);
    let missing: i64 =
        sqlx::query_scalar("SELECT count(*) FROM book_editions WHERE missing_since IS NOT NULL")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(missing, 3);
    // They aren't fetched again: the volume has them.
    let wanted = crate::book_release::wanted_comic(&f.pool, 7)
        .await
        .unwrap()
        .unwrap();
    let chapters = wanted.chapters.unwrap();
    assert!(!chapters.wants(10.0) && !chapters.wants(12.0) && chapters.wants(13.0));
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
}

#[tokio::test]
async fn nothing_moves_without_the_setting_or_for_a_series_not_wanted() {
    for change in [
        "UPDATE wanted_comics SET trash_collected = 0",
        "DELETE FROM wanted_comics",
    ] {
        let f = fixture().await;
        f.run(change).await;
        assert_eq!(trash_collected(&f.pool).await.unwrap(), 0, "{change}");
        assert_eq!(f.here(), ALL, "{change}");
    }
}

#[tokio::test]
async fn a_chapter_melete_didnt_place_or_that_changed_stays() {
    let f = fixture().await;
    // 9 came some other way, 10 was edited since, 11 is another file under the same name.
    f.run("DELETE FROM placed_files WHERE download_id = 9")
        .await;
    std::fs::write(f.at("Berserk/Chapter 010.cbz"), "marked up by its reader").unwrap();
    std::fs::rename(
        f.at("Berserk/Chapter 011.cbz"),
        f.at("Berserk/Chapter 011 old.cbz"),
    )
    .unwrap();
    std::fs::copy(
        f.at("Berserk/Chapter 011 old.cbz"),
        f.at("Berserk/Chapter 011.cbz"),
    )
    .unwrap();
    std::fs::remove_file(f.at("Berserk/Chapter 011 old.cbz")).unwrap();
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
}

#[tokio::test]
async fn nothing_moves_unless_the_volume_is_there_as_scanned_in_that_library() {
    // Gone since the scan, changed since, copy-protected, unreadable, or in another library.
    let f = fixture().await;
    std::fs::remove_file(f.at("Berserk/Volume 02.cbz")).unwrap();
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL[..4]);

    let f = fixture().await;
    std::fs::write(f.at("Berserk/Volume 02.cbz"), "half a volume").unwrap();
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);

    for change in [
        "UPDATE book_editions SET drm = 1 WHERE id = 2",
        "UPDATE book_editions SET read_error = 'damaged' WHERE id = 2",
        "INSERT INTO libraries (id, name, kind, path) VALUES (2, 'more', 'comics', '/more');
         UPDATE book_editions SET library_id = 2 WHERE id = 2",
    ] {
        let f = fixture().await;
        f.run(change).await;
        assert_eq!(trash_collected(&f.pool).await.unwrap(), 0, "{change}");
        assert_eq!(f.here(), ALL, "{change}");
    }
}

#[tokio::test]
async fn a_volume_whose_pages_dont_name_the_chapter_or_have_too_few_of_it_takes_none() {
    let f = fixture().await;
    f.run(
        "UPDATE book_pages SET name = 'Berserk v02 - ' || number || '.jpg';
         UPDATE book_editions SET pages = 20",
    )
    .await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    let f = fixture().await;
    // 18 pages of each in the volume is under three quarters of 30.
    f.run("UPDATE book_editions SET pages = 30 WHERE id > 2")
        .await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
}

#[tokio::test]
async fn a_chapter_being_read_or_put_back_before_stays() {
    let f = fixture().await;
    let reader = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    let now = unix_now() * 1000;
    f.run(&format!(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES ({reader}, 9, 'p003.jpg', 0, 0.2, {now}),
             ({reader}, 10, 'p019.jpg', 1, 1, {now});
         INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
             replaced_by, trashed_at, restored_at)
             VALUES (1, 'Berserk/Chapter 011.cbz', '.melete-trash/11/x', 1, 11, 'x', 1, 2);"
    ))
    .await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 1);
    assert_eq!(
        f.here(),
        [
            "Chapter 009.cbz",
            "Chapter 011.cbz",
            "Chapter 012.cbz",
            "Volume 02.cbz"
        ]
    );
}

#[tokio::test]
async fn a_chapter_someone_has_bookmarks_in_stays() {
    let f = fixture().await;
    let reader = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    f.run(&format!(
        "INSERT INTO book_marks (user_id, id, edition_id, kind, href, updated_at, seq)
         VALUES ({reader}, '00000000-0000-4000-8000-000000000001', 9, 'bookmark', 'p003.jpg', 1, 1)"
    ))
    .await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 2);
    assert_eq!(
        f.here(),
        ["Chapter 009.cbz", "Chapter 012.cbz", "Volume 02.cbz"]
    );
}

#[tokio::test]
async fn volumes_that_number_their_chapters_from_the_start_again_take_none() {
    // The second volume's chapters by its own numbering, 1 to 3.
    let f = fixture().await;
    f.run("DELETE FROM book_pages; UPDATE book_works SET series_order = 1 WHERE key = 'berserkc9'")
        .await;
    for chapter in 1..=3 {
        pages(&f, 2, chapter, 18).await;
    }
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);

    // Beside another volume that starts at the same chapter, neither can be told.
    let f = fixture().await;
    f.run(
        "INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (3, 'berserk3', 'Berserk 3', 1, '3', 3)",
    )
    .await;
    scanned(&f, 3, 3, "Berserk/Volume 03.cbz").await;
    pages(&f, 3, 9, 18).await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);

    // One that carries on from the volume before is as good as ever.
    f.run("DELETE FROM book_pages WHERE edition_id = 3").await;
    pages(&f, 3, 12, 18).await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 4);
}

#[tokio::test]
async fn a_volume_without_a_number_takes_none() {
    // Which chapters "9" and on are its own can't be told from where it stands.
    let f = fixture().await;
    f.run("UPDATE book_works SET series_number = NULL, series_order = NULL WHERE id = 2")
        .await;
    assert_eq!(trash_collected(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
}
