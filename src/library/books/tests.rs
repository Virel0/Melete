use std::path::Path;
use std::time::SystemTime;

use super::*;

async fn library(kind: LibraryKind, root: &Path) -> (SqlitePool, Library) {
    let pool = crate::db::open_in_memory().await;
    let config = super::super::LibraryConfig {
        name: kind.as_str().into(),
        kind,
        path: root.to_path_buf(),
    };
    let library = super::super::sync_config(&pool, &[config])
        .await
        .unwrap()
        .remove(0);
    (pool, library)
}

/// Writes `bytes` at `rel` under `root`, making its folders.
fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Each present edition: path, format, title and why it isn't read.
type EditionRow = (String, String, String, Option<String>);

async fn editions_of(pool: &SqlitePool) -> Vec<EditionRow> {
    sqlx::query_as(
        "SELECT rel_path, format, title, read_error FROM book_editions
         WHERE missing_since IS NULL ORDER BY rel_path",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Each work: key, title, series, number, and editions.
type WorkRow = (String, String, Option<String>, Option<String>, i64);

async fn works_of(pool: &SqlitePool) -> Vec<WorkRow> {
    sqlx::query_as(
        "SELECT w.key, w.title, s.name, w.series_number,
             (SELECT count(*) FROM book_editions e WHERE e.work_id = w.id)
         FROM book_works w LEFT JOIN book_series s ON s.id = w.series_id ORDER BY w.key",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn names_a_books_library_by_its_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // The same book as an EPUB and a PDF: one work.
    put(root, "Frank Herbert/Dune/Dune.epub", b"epub");
    put(root, "Frank Herbert/Dune/Dune.pdf", b"%PDF-1.7");
    put(
        root,
        "Frank Herbert/Dune Saga/02 Dune Messiah/book.epub",
        b"epub",
    );
    put(root, "Kindle.azw3", b"BOOKMOBI");
    put(root, "notes.txt", b"not a book");
    let (pool, library) = library(LibraryKind::Books, root).await;

    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.added, report.unparsed), (4, 4, 1));
    let rows = editions_of(&pool).await;
    let shown: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.0.as_str(), r.1.as_str(), r.2.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "Frank Herbert/Dune Saga/02 Dune Messiah/book.epub",
                "epub",
                "Dune Messiah"
            ),
            ("Frank Herbert/Dune/Dune.epub", "epub", "Dune"),
            ("Frank Herbert/Dune/Dune.pdf", "pdf", "Dune"),
            ("Kindle.azw3", "azw3", "Kindle"),
        ]
    );
    assert!(rows[3].3.as_deref().unwrap().contains("aren't read"));
    assert_eq!(
        works_of(&pool).await,
        [
            (
                format!("file:{}:Kindle.azw3", library.id),
                "Kindle".to_owned(),
                None,
                None,
                1
            ),
            (
                "name:frankherbert\u{1f}dune".to_owned(),
                "Dune".to_owned(),
                None,
                None,
                2
            ),
            (
                "name:frankherbert\u{1f}dunemessiah".to_owned(),
                "Dune Messiah".to_owned(),
                Some("Dune Saga".to_owned()),
                Some("2".to_owned()),
                1
            ),
        ]
    );
    let authors: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT e.rel_path, p.name, c.position FROM book_credits c
         JOIN book_people p ON p.id = c.person_id JOIN book_editions e ON e.id = c.edition_id
         WHERE c.role = 'author' ORDER BY e.rel_path",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(authors.len(), 3);
    assert!(
        authors
            .iter()
            .all(|(_, name, position)| name == "Frank Herbert" && *position == 0)
    );
}

#[tokio::test]
async fn names_a_comics_library_and_its_folders_of_images() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        "Some Manga/Some Manga v03 (2019) (Digital).cbz",
        b"zip",
    );
    put(root, "Some Manga/Some Manga v04.cbr", b"Rar!");
    // A lone cover beside the volumes isn't a comic; a folder of pages is.
    put(root, "Some Manga/cover.jpg", b"j");
    put(root, "Webtoon/Chapter 012.5/01.jpg", b"j");
    put(root, "Webtoon/Chapter 012.5/02.jpg", b"j");
    let (pool, library) = library(LibraryKind::Comics, root).await;

    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.unparsed), (3, 1));
    let rows = editions_of(&pool).await;
    let formats: Vec<(&str, &str)> = rows.iter().map(|r| (r.0.as_str(), r.1.as_str())).collect();
    assert_eq!(
        formats,
        [
            ("Some Manga/Some Manga v03 (2019) (Digital).cbz", "cbz"),
            ("Some Manga/Some Manga v04.cbr", "cbr"),
            ("Webtoon/Chapter 012.5", "images"),
        ]
    );
    let keys: Vec<(String, Option<String>)> = works_of(&pool)
        .await
        .into_iter()
        .map(|w| (w.0, w.3))
        .collect();
    assert_eq!(
        keys,
        [
            ("series:somemanga\u{1f}3".to_owned(), Some("3".to_owned())),
            ("series:somemanga\u{1f}4".to_owned(), Some("4".to_owned())),
            (
                "series:webtoon\u{1f}12.5".to_owned(),
                Some("12.5".to_owned())
            ),
        ]
    );
    let published: Option<String> =
        sqlx::query_scalar("SELECT published FROM book_editions WHERE format = 'cbz'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(published.as_deref(), Some("2019"));
}

#[tokio::test]
async fn reads_only_what_changed_and_notes_what_went() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "A/One.epub", b"one");
    put(root, "A/Two.epub", b"two");
    let (pool, library) = library(LibraryKind::Books, root).await;
    super::super::scan(&pool, &library).await.unwrap();

    // Rows are left alone when the file hasn't changed.
    sqlx::query("UPDATE book_editions SET title = 'kept' WHERE rel_path = 'A/One.epub'")
        .execute(&pool)
        .await
        .unwrap();
    std::fs::remove_file(root.join("A/Two.epub")).unwrap();
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(
        (report.files, report.added, report.newly_missing),
        (1, 0, 1)
    );
    assert_eq!(editions_of(&pool).await[0].2, "kept");

    // Changed, it's read again; back, it's present again.
    put(root, "A/One.epub", b"one again");
    later(&root.join("A/One.epub"));
    put(root, "A/Two.epub", b"two");
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(
        (report.files, report.added, report.newly_missing),
        (2, 0, 0)
    );
    let titles: Vec<String> = editions_of(&pool).await.into_iter().map(|r| r.2).collect();
    assert_eq!(titles, ["One", "Two"]);
}

/// Moves a file's time a minute on, so a scan sees it changed whatever its size.
fn later(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() + std::time::Duration::from_secs(60))
        .unwrap();
}
