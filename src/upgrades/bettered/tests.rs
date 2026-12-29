use super::*;

/// A books library with Dune as a 400-page PDF that download 1 placed and as an EPUB of 150,000
/// words that download 2 placed since, and a comics library with a volume in black and white
/// from download 11 and coloured from download 12. Upgrades are on.
struct Fixture {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

const PDF: &str = "books/Dune/Dune.pdf";
const EPUB: &str = "books/Dune/Dune.epub";
const PLAIN: &str = "comics/Berserk/Volume 03.cbz";
const COLOURED: &str = "comics/Berserk/Volume 03 (Coloured).cbz";
const ALL: [&str; 4] = [PDF, EPUB, PLAIN, COLOURED];

impl Fixture {
    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// Which of the four files are where they were.
    fn here(&self) -> Vec<&'static str> {
        ALL.into_iter().filter(|f| self.at(f).exists()).collect()
    }

    async fn run(&self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Adds edition `id` of `work` at `path`, as a scan of the file there would, placed by
    /// download `id`.
    async fn placed(&self, id: i64, work: i64, path: &str) {
        std::fs::write(self.at(path), format!("the file {path}")).unwrap();
        let found = std::fs::metadata(self.at(path)).unwrap();
        let (library, rel) = match path.strip_prefix("books/") {
            Some(rel) => (1, rel),
            None => (2, path.strip_prefix("comics/").unwrap()),
        };
        sqlx::query(
            "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (?, ?, ?, ?, ?, ?, 1, 1, 1, ?, 'x')",
        )
        .bind(id)
        .bind(library)
        .bind(rel)
        .bind(rel.rsplit_once('.').unwrap().1)
        .bind(i64::try_from(found.len()).unwrap())
        .bind(std::os::unix::fs::MetadataExt::mtime(&found))
        .bind(work)
        .execute(&self.pool)
        .await
        .unwrap();
        crate::transfer::record_placed(&self.pool, id, &self.at(path))
            .await
            .unwrap();
    }

    /// Gives edition `id` pages 0 to `count` - 1.
    async fn pages(&self, id: i64, count: i64) {
        self.run(&format!(
            "DELETE FROM book_pages WHERE edition_id = {id};
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < {count})
             INSERT INTO book_pages (edition_id, number, name) SELECT {id}, i, 'p' || i FROM n"
        ))
        .await;
    }
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    for folder in ["books/Dune", "comics/Berserk"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for (id, kind) in [(1, "books"), (2, "comics")] {
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(kind)
            .bind(kind)
            .bind(dir.path().join(kind).to_string_lossy())
            .execute(&pool)
            .await
            .unwrap();
    }
    let f = Fixture { pool, dir };
    f.run(
        r#"INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, colour, monitored, wants, follow_new,
             added_at) VALUES (7, 'Berserk', 'berserk', 1, 'colour', 1, 'all', 1, 0);
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (40, 'name:dune', 'Dune', NULL, NULL, NULL),
                 (3, 'berserk3', 'Berserk 3', 1, '3', 3);
         INSERT INTO downloads (id, infohash, title, wanted_book_id, wanted_comic_id, decision,
             state, added_at, updated_at)
             VALUES (1, lower(hex(randomblob(20))), 'x', 4, NULL, '{}', 'imported', 0, 0),
                 (2, lower(hex(randomblob(20))), 'x', 4, NULL, '{}', 'imported', 0, 0),
                 (11, lower(hex(randomblob(20))), 'x', NULL, 7, '{"fallback": true, "coloured": false}', 'imported', 0, 0),
                 (12, lower(hex(randomblob(20))), 'x', NULL, 7, '{"fallback": false, "coloured": true}', 'imported', 0, 0);
         INSERT INTO book_upgrades (id, enabled, updated_at) VALUES (1, 1, 0);"#,
    )
    .await;
    f.placed(1, 40, PDF).await;
    f.placed(2, 40, EPUB).await;
    f.placed(11, 3, PLAIN).await;
    f.placed(12, 3, COLOURED).await;
    f.pages(1, 400).await;
    f.run(
        "INSERT INTO book_chapters (edition_id, number, parts, words, images)
             VALUES (2, 0, '[\"a\"]', 100000, 0), (2, 1, '[\"b\"]', 50000, 0)",
    )
    .await;
    f.pages(11, 200).await;
    f.pages(12, 190).await;
    f
}

#[tokio::test]
async fn what_a_better_copy_replaces_goes_to_the_trash() {
    let f = fixture().await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 2);
    assert_eq!(f.here(), [EPUB, COLOURED]);
    assert!(f.at("books/.melete-trash/1/Dune/Dune.pdf").exists());
    assert!(
        f.at("comics/.melete-trash/11/Berserk/Volume 03.cbz")
            .exists()
    );
    let kept: Vec<(String, String)> =
        sqlx::query_as("SELECT reason, replaced_by FROM trashed_files ORDER BY id")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    let replaced = |by: &str| ("upgrade".to_owned(), by.to_owned());
    assert_eq!(
        kept,
        [
            replaced("Dune/Dune.epub"),
            replaced("Berserk/Volume 03 (Coloured).cbz")
        ]
    );
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
}

#[tokio::test]
async fn nothing_moves_while_upgrades_are_off() {
    for change in [
        "UPDATE book_upgrades SET enabled = 0",
        "DELETE FROM book_upgrades",
    ] {
        let f = fixture().await;
        f.run(change).await;
        assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0, "{change}");
        assert_eq!(f.here(), ALL, "{change}");
    }
}

#[tokio::test]
async fn a_file_melete_didnt_place_or_that_changed_stays() {
    // Either copy came some other way, for something else, or isn't wanted any more.
    for change in [
        "DELETE FROM placed_files WHERE download_id IN (1, 11)",
        "DELETE FROM placed_files WHERE download_id IN (2, 12)",
        "UPDATE downloads SET state = 'failed' WHERE id IN (2, 12)",
        "UPDATE downloads SET wanted_book_id = NULL, wanted_comic_id = 7 WHERE id = 2;
         UPDATE downloads SET wanted_book_id = 4, wanted_comic_id = NULL WHERE id = 12",
        "UPDATE downloads SET wanted_book_id = NULL, wanted_comic_id = NULL",
        // Brought home unchecked, so what either is can't be told.
        "UPDATE downloads SET import_anyway = 1 WHERE id IN (2, 12)",
        "UPDATE downloads SET import_anyway = 1 WHERE id IN (1, 11)",
    ] {
        let f = fixture().await;
        f.run(change).await;
        assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0, "{change}");
        assert_eq!(f.here(), ALL, "{change}");
    }
    // Written in since, or another file under the same name.
    let f = fixture().await;
    std::fs::write(f.at(PDF), "with someone's notes in it").unwrap();
    std::fs::copy(f.at(PLAIN), f.at("copy.cbz")).unwrap();
    std::fs::rename(f.at("copy.cbz"), f.at(PLAIN)).unwrap();
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
}

#[tokio::test]
async fn nothing_moves_unless_the_better_copy_is_there_whole_and_can_be_read() {
    for change in [
        "UPDATE book_editions SET read_error = 'damaged' WHERE id IN (2, 12)",
        "UPDATE book_editions SET drm = 1 WHERE id IN (2, 12)",
        "UPDATE book_editions SET missing_since = 1 WHERE id IN (2, 12)",
        // Another book, or another volume, by what the files say.
        "INSERT INTO book_works (id, key, title) VALUES (99, 'other', 'Other');
         UPDATE book_editions SET work_id = 99 WHERE id IN (2, 12)",
        // A sample's few chapters, or few pages.
        "UPDATE book_chapters SET words = 39000;
         DELETE FROM book_pages WHERE edition_id = 12 AND number >= 149",
        // In another language, by what the file or the release's name says.
        "UPDATE book_editions SET language = 'fr' WHERE id IN (2, 12)",
        "UPDATE downloads SET title = 'Dune and Berserk v03 French' WHERE id IN (2, 12)",
        // Not counted by the scan.
        "DELETE FROM book_chapters; DELETE FROM book_pages",
    ] {
        let f = fixture().await;
        f.run(change).await;
        assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0, "{change}");
        assert_eq!(f.here(), ALL, "{change}");
    }
    let f = fixture().await;
    std::fs::remove_file(f.at(EPUB)).unwrap();
    std::fs::write(f.at(COLOURED), "half a volume").unwrap();
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), [PDF, PLAIN, COLOURED]);
}

#[tokio::test]
async fn only_the_worse_copy_moves() {
    // PDF is ranked first: the EPUB goes, and the manga isn't wanted in colour any more.
    let f = fixture().await;
    f.run(
        r#"INSERT INTO book_release_rules (id, rules, updated_at) VALUES (1,
             '{"books":["PDF","EPUB"],"audiobooks":["M4B"],"comics":["CBZ"],"colour_fallback":true}', 0);
         UPDATE wanted_comics SET colour = 'black_and_white'"#,
    )
    .await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 1);
    assert_eq!(f.here(), [PDF, PLAIN, COLOURED]);
}

#[tokio::test]
async fn a_book_being_read_or_put_back_before_stays() {
    let f = fixture().await;
    let reader = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    let now = unix_now() * 1000;
    f.run(&format!(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES ({reader}, 1, 'p080.jpg', 0, 0.2, {now});
         INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
             replaced_by, trashed_at, restored_at)
             VALUES (2, 'Berserk/Volume 03.cbz', '.melete-trash/11/x', 1, 11, 'x', 1, 2);"
    ))
    .await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
}

#[tokio::test]
async fn a_book_someone_has_marks_in_stays_until_theyre_deleted() {
    let f = fixture().await;
    let reader = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    f.run(&format!(
        "INSERT INTO book_marks (user_id, id, edition_id, kind, href, updated_at, seq)
         VALUES ({reader}, '00000000-0000-4000-8000-000000000001', 1, 'bookmark', 'p080.jpg', 1, 1),
             ({reader}, '00000000-0000-4000-8000-000000000002', 11, 'bookmark', 'p003.jpg', 1, 2)"
    ))
    .await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
    f.run("UPDATE book_marks SET kind = NULL, href = NULL, deleted_at = 2 WHERE edition_id = 1")
        .await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 1);
    assert_eq!(f.here(), [EPUB, PLAIN, COLOURED]);
}

#[tokio::test]
async fn a_book_being_read_in_koreader_stays_until_its_finished() {
    let f = fixture().await;
    let reader = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    let read = async |edition: i64, at: i64, progression: f64| {
        f.run(&format!(
            "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at,
                 last_at, read_ms, from_progression, progression, furthest)
             SELECT {reader}, id, work_id, 'koreader', {at}, {at}, 0, 0, {progression},
                 {progression} FROM book_editions WHERE id = {edition}"
        ))
        .await;
    };
    let now = unix_now() * 1000;
    // KOReader's place in a text is kept as a sitting only.
    read(1, now - 2000, 0.5).await;
    read(11, now - 2000, 0.5).await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 0);
    assert_eq!(f.here(), ALL);
    read(1, now - 1000, 0.99).await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 1);
    assert_eq!(f.here(), [EPUB, PLAIN, COLOURED]);
}

#[tokio::test]
async fn where_people_were_is_carried_over() {
    let f = fixture().await;
    let alice = crate::auth::testing::user(&f.pool, "alice", false).await.id;
    let bob = crate::auth::testing::user(&f.pool, "bob", false).await.id;
    // Alice finished both; Bob stopped long ago halfway through each, and has a place of his own
    // in neither.
    f.run(&format!(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at)
         VALUES ({alice}, 1, 'p399.jpg', 1, 1, 5), ({alice}, 11, 'p199.jpg', 1, 1, 6),
             ({bob}, 1, 'p200.jpg', 0, 0.5, 7), ({bob}, 11, 'p100.jpg', 0, 0.5, 8)"
    ))
    .await;
    assert_eq!(trash_bettered(&f.pool).await.unwrap(), 2);
    let places: Vec<(i64, i64, String, f64, i64)> = sqlx::query_as(
        "SELECT user_id, edition_id, href, total_progression, updated_at FROM book_progress
         WHERE edition_id IN (2, 12) ORDER BY edition_id, user_id",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        places,
        [
            (alice, 2, "chapters/c001.json".to_owned(), 1.0, 5),
            (alice, 12, "p189.jpg".to_owned(), 1.0, 6),
            (bob, 12, "p095.jpg".to_owned(), 0.5, 8),
        ]
    );
}
