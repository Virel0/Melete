use std::path::Path;

use super::*;
use crate::books::epub::testing::epub;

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

/// Each present edition: path, format, title, read error and whether it's protected.
type EditionRow = (String, String, String, Option<String>, bool);

async fn editions_of(pool: &SqlitePool) -> Vec<EditionRow> {
    sqlx::query_as(
        "SELECT rel_path, format, title, read_error, drm FROM book_editions
         WHERE missing_since IS NULL ORDER BY rel_path",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn credits_of(pool: &SqlitePool, rel_path: &str) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT c.role, p.name FROM book_credits c
         JOIN book_people p ON p.id = c.person_id
         JOIN book_editions e ON e.id = c.edition_id
         WHERE e.rel_path = ? ORDER BY c.role, c.position",
    )
    .bind(rel_path)
    .fetch_all(pool)
    .await
    .unwrap()
}

const DUNE: &str = r#"<dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator>
    <dc:identifier>urn:isbn:9780441172719</dc:identifier><dc:language>en</dc:language>
    <meta name="calibre:series" content="Dune Saga"/><meta name="calibre:series_index" content="1"/>"#;

#[tokio::test]
async fn reads_a_books_library() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    epub(&root.join("Frank Herbert/Dune/Dune.epub"), DUNE, &[]);
    // The same book as a PDF, named only by its folders: one work with the EPUB.
    std::fs::write(root.join("Frank Herbert/Dune/Dune.pdf"), b"%PDF-1.7").unwrap();
    // Nothing in its package: named from its folders.
    epub(&root.join("Jane Austen/Persuasion/book.epub"), "", &[]);
    epub(
        &root.join("Someone/Locked.epub"),
        "<dc:title>Locked</dc:title>",
        &[("META-INF/rights.xml", b"<rights/>")],
    );
    std::fs::write(root.join("Kindle.azw3"), b"BOOKMOBI").unwrap();
    std::fs::write(root.join("Broken.epub"), b"not a zip").unwrap();
    std::fs::write(root.join("notes.txt"), b"not a book").unwrap();
    let (pool, library) = library(LibraryKind::Books, root).await;

    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.added, report.unparsed), (6, 6, 2));
    let rows = editions_of(&pool).await;
    let row = |path: &str| rows.iter().find(|r| r.0 == path).unwrap().clone();
    assert_eq!(row("Frank Herbert/Dune/Dune.epub").2, "Dune");
    assert_eq!(row("Frank Herbert/Dune/Dune.pdf").1, "pdf");
    assert_eq!(row("Jane Austen/Persuasion/book.epub").2, "Persuasion");
    assert!(row("Someone/Locked.epub").4, "copy protection noted");
    assert!(row("Kindle.azw3").3.unwrap().contains("aren't read"));
    assert!(row("Broken.epub").3.unwrap().contains("ZIP"));
    assert_eq!(
        credits_of(&pool, "Jane Austen/Persuasion/book.epub").await,
        [("author".to_owned(), "Jane Austen".to_owned())]
    );

    type WorkRow = (String, String, Option<String>, Option<String>, i64);
    let works: Vec<WorkRow> = sqlx::query_as(
        "SELECT w.key, w.title, s.name, w.series_number,
             (SELECT count(*) FROM book_editions e WHERE e.work_id = w.id)
         FROM book_works w LEFT JOIN book_series s ON s.id = w.series_id
         WHERE w.key LIKE 'name:%' AND w.key NOT LIKE 'name:someone%' ORDER BY w.key",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        works,
        [
            (
                "name:frankherbert\u{1f}dune".to_owned(),
                "Dune".to_owned(),
                Some("Dune Saga".to_owned()),
                Some("1".to_owned()),
                2
            ),
            (
                "name:janeausten\u{1f}persuasion".to_owned(),
                "Persuasion".to_owned(),
                None,
                None,
                1
            ),
        ]
    );
    let (isbn, language, cover): (Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT isbn, language, cover FROM book_editions WHERE rel_path LIKE '%Dune.epub'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(isbn.as_deref(), Some("9780441172719"));
    assert_eq!(language.as_deref(), Some("en"));
    assert_eq!(cover.as_deref(), Some("OEBPS/images/cover art.png"));
}

#[tokio::test]
async fn reads_only_what_changed_and_notes_what_went() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    epub(&root.join("A/One.epub"), "<dc:title>One</dc:title>", &[]);
    epub(&root.join("A/Two.epub"), "<dc:title>Two</dc:title>", &[]);
    let (pool, library) = library(LibraryKind::Books, root).await;
    super::super::scan(&pool, &library).await.unwrap();

    // Read rows are left alone when the file hasn't changed.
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
    epub(
        &root.join("A/One.epub"),
        "<dc:title>One again</dc:title>",
        &[],
    );
    filetime_later(&root.join("A/One.epub"));
    epub(&root.join("A/Two.epub"), "<dc:title>Two</dc:title>", &[]);
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(
        (report.files, report.added, report.newly_missing),
        (2, 0, 0)
    );
    let titles: Vec<String> = editions_of(&pool).await.into_iter().map(|r| r.2).collect();
    assert_eq!(titles, ["One again", "Two"]);
}

/// Moves a file's time a minute on, so a scan sees it changed whatever its size.
fn filetime_later(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    let later = SystemTime::now() + std::time::Duration::from_secs(60);
    file.set_modified(later).unwrap();
}

/// Writes `bytes` at `rel` under `root`, making its folders.
fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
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

// Comics are named from their paths until their archives are read.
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
async fn files_read_by_an_older_reader_are_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    epub(&root.join("A/One.epub"), "<dc:title>One</dc:title>", &[]);
    let (pool, library) = library(LibraryKind::Books, root).await;
    super::super::scan(&pool, &library).await.unwrap();
    sqlx::query("UPDATE book_editions SET title = 'old', read_version = read_version - 1")
        .execute(&pool)
        .await
        .unwrap();

    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.added), (1, 0));
    assert_eq!(editions_of(&pool).await[0].2, "One");
}
