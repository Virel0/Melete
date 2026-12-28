use std::path::Path;

use super::*;
use crate::books::archive::testing::zip;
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

const COMIC_INFO: &[u8] = br#"<ComicInfo><Series>Some Manga</Series><Number>3</Number>
    <Writer>Mangaka</Writer><Manga>YesAndRightToLeft</Manga><AgeRating>Teen</AgeRating>
    <Pages><Page Image="1" Type="FrontCover"/><Page Image="2" DoublePage="True"/></Pages></ComicInfo>"#;

/// The start of a PNG `width` by `height`: all a scan reads of a page.
fn page(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(width.to_be_bytes());
    png.extend(height.to_be_bytes());
    png.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    png
}

/// Pages of an edition: name, kind, double, chapter.
type PageRow = (String, Option<String>, bool, Option<String>);

async fn pages_of(pool: &SqlitePool, rel_path: &str) -> Vec<PageRow> {
    sqlx::query_as(
        "SELECT p.name, p.kind, p.double, p.chapter FROM book_pages p
         JOIN book_editions e ON e.id = p.edition_id WHERE e.rel_path = ? ORDER BY p.number",
    )
    .bind(rel_path)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn reads_a_comics_library() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    zip(
        &root.join("Some Manga/Some Manga v03.cbz"),
        &[
            ("p10.jpg", &page(300, 150)),
            ("p2.jpg", &page(100, 150)),
            ("p1.jpg", &page(100, 150)),
            ("ComicInfo.xml", COMIC_INFO),
            ("__MACOSX/._p1.jpg", b"j"),
            ("../escape.jpg", b"j"),
        ],
    );
    // Chapters in folders inside the archive.
    zip(
        &root.join("Other/Other v01.cbz"),
        &[
            ("Chapter 2/01.png", &page(10, 15)),
            ("Chapter 1/01.png", &page(10, 15)),
            ("Chapter 1/02.png", &page(10, 15)),
        ],
    );
    for name in ["01.jpg", "02.jpg"] {
        let path = root.join("Webtoon/Chapter 012.5").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, page(80, 2400)).unwrap();
    }
    // A lone cover beside the volumes isn't a comic.
    std::fs::write(root.join("Some Manga/cover.jpg"), b"j").unwrap();
    std::fs::write(root.join("Some Manga/Some Manga v04.cbr"), b"Rar!").unwrap();
    let (pool, library) = library(LibraryKind::Comics, root).await;

    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.unparsed), (4, 1));
    let rows = editions_of(&pool).await;
    let formats: Vec<(&str, &str)> = rows.iter().map(|r| (r.0.as_str(), r.1.as_str())).collect();
    assert_eq!(
        formats,
        [
            ("Other/Other v01.cbz", "cbz"),
            ("Some Manga/Some Manga v03.cbz", "cbz"),
            ("Some Manga/Some Manga v04.cbr", "cbr"),
            ("Webtoon/Chapter 012.5", "images"),
        ]
    );
    assert_eq!(
        pages_of(&pool, "Some Manga/Some Manga v03.cbz").await,
        [
            ("p1.jpg".to_owned(), None, false, None),
            (
                "p2.jpg".to_owned(),
                Some("FrontCover".to_owned()),
                false,
                None
            ),
            ("p10.jpg".to_owned(), None, true, None),
        ]
    );
    let (direction, age, pages, cover): (Option<String>, Option<i64>, i64, String) =
        sqlx::query_as(
            "SELECT reading_direction, age_rating, pages, cover FROM book_editions
             WHERE rel_path = 'Some Manga/Some Manga v03.cbz'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        (direction.as_deref(), age, pages, cover.as_str()),
        (Some("rtl"), Some(13), 3, "p2.jpg")
    );
    let chapters: Vec<Option<String>> = pages_of(&pool, "Other/Other v01.cbz")
        .await
        .into_iter()
        .map(|p| p.3)
        .collect();
    assert_eq!(
        chapters,
        [
            Some("Chapter 1".into()),
            Some("Chapter 1".into()),
            Some("Chapter 2".into())
        ]
    );
    let works: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT w.key, w.series_number FROM book_works w ORDER BY w.key")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        works,
        [
            ("series:other\u{1f}1".to_owned(), Some("1".to_owned())),
            ("series:somemanga\u{1f}3".to_owned(), Some("3".to_owned())),
            ("series:somemanga\u{1f}4".to_owned(), Some("4".to_owned())),
            (
                "series:webtoon\u{1f}c12.5".to_owned(),
                Some("c12.5".to_owned())
            ),
        ]
    );
}

#[tokio::test]
async fn a_chapter_and_the_volume_of_its_number_are_two_works() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let info =
        |rest: &str| format!("<ComicInfo><Series>Berserk</Series>{rest}</ComicInfo>").into_bytes();
    let comic = |path: &str, details: Option<Vec<u8>>| {
        let page = page(10, 15);
        let mut held: Vec<(&str, &[u8])> = vec![("1.png", &page)];
        if let Some(details) = &details {
            held.push(("ComicInfo.xml", details));
        }
        zip(&root.join(path), &held);
    };
    comic("Berserk/Volume 12.cbz", None);
    comic("Berserk/Chapter 012.cbz", None);
    // Its number is its first chapter's; its volume is what its name says.
    comic(
        "Berserk/Volume 03.cbz",
        Some(info("<Number>17</Number><Volume>3</Volume>")),
    );
    // A chapter whose details give only the volume it's from.
    comic("Berserk/Chapter 020.cbz", Some(info("<Volume>3</Volume>")));
    let (pool, library) = library(LibraryKind::Comics, root).await;
    super::super::scan(&pool, &library).await.unwrap();
    let numbers = || async {
        sqlx::query_as::<_, (String, String, f64, bool)>(
            "SELECT e.rel_path, w.series_number, w.series_order, w.chapter FROM book_editions e
             JOIN book_works w ON w.id = e.work_id ORDER BY e.rel_path",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let read = [
        (
            "Berserk/Chapter 012.cbz".to_owned(),
            "c12".to_owned(),
            12.0,
            true,
        ),
        (
            "Berserk/Chapter 020.cbz".to_owned(),
            "c20".to_owned(),
            20.0,
            true,
        ),
        (
            "Berserk/Volume 03.cbz".to_owned(),
            "3".to_owned(),
            3.0,
            false,
        ),
        (
            "Berserk/Volume 12.cbz".to_owned(),
            "12".to_owned(),
            12.0,
            false,
        ),
    ];
    assert_eq!(numbers().await, read);

    // Read before chapters were told apart: chapter 20 has its work to itself and keeps it,
    // chapter 12 shares one with volume 12, which stays the volume's.
    sqlx::raw_sql(
        "UPDATE book_works SET key = replace(key, 'c20', '20'), series_number = '20'
             WHERE series_number = 'c20';
         UPDATE book_editions SET work_id = (SELECT id FROM book_works WHERE series_number = '12')
             WHERE rel_path = 'Berserk/Chapter 012.cbz';
         DELETE FROM book_works WHERE series_number = 'c12';
         UPDATE book_editions SET read_version = 6;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let work = |path: &'static str| {
        sqlx::query_scalar::<_, i64>("SELECT work_id FROM book_editions WHERE rel_path = ?")
            .bind(path)
            .fetch_one(&pool)
    };
    let before = (
        work("Berserk/Chapter 020.cbz").await.unwrap(),
        work("Berserk/Volume 12.cbz").await.unwrap(),
    );
    super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(numbers().await, read);
    let after = (
        work("Berserk/Chapter 020.cbz").await.unwrap(),
        work("Berserk/Volume 12.cbz").await.unwrap(),
    );
    assert_eq!(after, before);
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

/// How many present editions `access` may see.
async fn seen_by(pool: &SqlitePool, access: &crate::access::Access) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM book_editions e WHERE e.missing_since IS NULL AND {}",
        access.edition_sql("e")
    )))
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_rating_raised_in_a_folders_comicinfo_hides_it_after_a_rescan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("Kids/Vol 1");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["01.jpg", "02.jpg"] {
        std::fs::write(folder.join(name), page(10, 15)).unwrap();
    }
    let info = |rating: &str| format!("<ComicInfo><AgeRating>{rating}</AgeRating></ComicInfo>");
    std::fs::write(folder.join("ComicInfo.xml"), info("Everyone")).unwrap();
    let (pool, library) = library(LibraryKind::Comics, root).await;
    super::super::scan(&pool, &library).await.unwrap();
    let child = crate::access::Access::limited(None, Some(13));
    assert_eq!(seen_by(&pool, &child).await, 1);

    // Only its ComicInfo.xml changes; the pages are as they were.
    std::fs::write(folder.join("ComicInfo.xml"), info("Adults Only 18+")).unwrap();
    filetime_later(&folder.join("ComicInfo.xml"));
    super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(seen_by(&pool, &child).await, 0);
    assert_eq!(editions_of(&pool).await.len(), 1);
}

/// Moves a file's time a minute on, so a scan sees it changed whatever its size.
fn filetime_later(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    let later = SystemTime::now() + std::time::Duration::from_secs(60);
    file.set_modified(later).unwrap();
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

#[tokio::test]
async fn a_hostile_archive_is_noted_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A ComicInfo.xml that nests without end, in an otherwise fine archive.
    let deep = "<a>".repeat(10_000);
    zip(
        &root.join("Deep/Deep v01.cbz"),
        &[
            ("01.jpg", &page(10, 15)),
            ("ComicInfo.xml", deep.as_bytes()),
        ],
    );
    // A huge ComicInfo.xml, which deflates to almost nothing.
    let huge = vec![b' '; 8 << 20];
    zip(
        &root.join("Huge/Huge v01.cbz"),
        &[("01.jpg", &page(10, 15)), ("ComicInfo.xml", &huge)],
    );
    let (pool, library) = library(LibraryKind::Comics, root).await;
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(report.unparsed, 2);
    let errors: Vec<String> = editions_of(&pool)
        .await
        .into_iter()
        .filter_map(|r| r.3)
        .collect();
    assert!(errors[0].contains("deeper"), "{errors:?}");
    assert!(errors[1].contains("more than"), "{errors:?}");
}

#[tokio::test]
async fn an_archive_whose_pages_overlap_is_noted_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("Overlap/Overlap v01.cbz");
    zip(
        &path,
        &[("01.jpg", &page(10, 15)), ("02.jpg", &page(10, 15))],
    );
    // Point the second page's entry at the first page's data.
    let mut bytes = std::fs::read(&path).unwrap();
    let second = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    bytes[second + 42..second + 46].copy_from_slice(&0u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let (pool, library) = library(LibraryKind::Comics, root).await;
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(report.unparsed, 1);
    let errors: Vec<String> = editions_of(&pool)
        .await
        .into_iter()
        .filter_map(|r| r.3)
        .collect();
    assert!(errors[0].contains("overlap"), "{errors:?}");
}

#[test]
fn chapters_come_from_folders_then_names() {
    let names = |list: &[&str]| -> Vec<String> { list.iter().map(|s| (*s).to_owned()).collect() };
    assert_eq!(
        comics::chapters(&names(&[
            "c012 (v04) - p000.jpg",
            "c012.5 - p001.jpg",
            "credits.jpg"
        ])),
        [Some("12".into()), Some("12.5".into()), None]
    );
    assert_eq!(
        comics::chapters(&names(&["a/1.jpg", "b/x/1.jpg"])),
        [Some("a".into()), Some("x".into())]
    );
}

#[tokio::test]
async fn pages_have_their_sizes_and_a_page_that_cant_be_drawn_is_noted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A spread, wider than tall, with no ComicInfo to say so.
    zip(
        &root.join("Wide/Wide v01.cbz"),
        &[("1.png", &page(100, 150)), ("2.png", &page(300, 150))],
    );
    zip(
        &root.join("Text/Text v01.cbz"),
        &[("1.png", &page(100, 150)), ("2.png", b"not an image")],
    );
    zip(
        &root.join("Vast/Vast v01.cbz"),
        &[("1.png", &page(20_000, 20_000))],
    );
    let (pool, library) = library(LibraryKind::Comics, root).await;
    let report = super::super::scan(&pool, &library).await.unwrap();
    assert_eq!((report.files, report.unparsed), (3, 2));

    let sizes: Vec<(i64, i64, bool)> = sqlx::query_as(
        "SELECT p.width, p.height, p.double FROM book_pages p
         JOIN book_editions e ON e.id = p.edition_id
         WHERE e.rel_path = 'Wide/Wide v01.cbz' ORDER BY p.number",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(sizes, [(100, 150, false), (300, 150, true)]);
    let errors: Vec<(String, String)> = editions_of(&pool)
        .await
        .into_iter()
        .filter_map(|r| Some((r.0, r.3?)))
        .collect();
    assert_eq!(errors.len(), 2);
    assert!(errors[0].1.contains("isn't an image"), "{errors:?}");
    assert!(errors[1].1.contains("more pixels"), "{errors:?}");
}

#[test]
fn a_pdfs_pages_are_measured_by_the_pdf_reader() {
    use crate::books::pdf::testing::{pdf, renderer};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, pdf(&[(600, 800), (1200, 800)])).unwrap();
    let read = comics::pdf(&renderer(), &path).unwrap();
    assert_eq!(read.error, None);
    assert_eq!(read.cover.as_deref(), Some("0"));
    let pages: Vec<_> = read
        .pages
        .unwrap()
        .into_iter()
        .map(|p| (p.name, p.width, p.height, p.double))
        .collect();
    assert_eq!(
        pages,
        [("0".into(), 600, 800, false), ("1".into(), 1200, 800, true)]
    );
    std::fs::write(&path, b"not a pdf").unwrap();
    assert!(comics::pdf(&renderer(), &path).unwrap().error.is_some());
}

#[test]
fn an_encrypted_pdf_is_copy_protected_and_one_not_read_in_time_is_read_again() {
    use crate::books::pdf::testing::{ENCRYPTED, pdf, renderer};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, ENCRYPTED).unwrap();
    let read = comics::pdf(&renderer(), &path).unwrap();
    assert!(read.drm);
    assert_eq!((read.pages, read.error), (None, None));
    // A reader that fails this once (here, a program that isn't one) leaves the PDF for the
    // next scan, rather than noting it can't be read.
    std::fs::write(&path, pdf(&[(600, 800)])).unwrap();
    assert_eq!(comics::pdf(Path::new("/bin/false"), &path), None);
}

#[tokio::test]
async fn cbr_and_cb7_comics_are_read_like_cbz() {
    use crate::books::unpacked::testing::{rar4, rar5, seven_zip};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (first, second) = (page(100, 150), page(300, 150));
    let files: [(&str, &[u8]); 3] = [
        ("p10.png", &second),
        ("p2.png", &first),
        ("ComicInfo.xml", COMIC_INFO),
    ];
    let folder = root.join("Some Manga");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("v01.cbr"), rar5(&files)).unwrap();
    std::fs::write(folder.join("v02.cbr"), rar4(&files)).unwrap();
    let loose = tempfile::tempdir().unwrap();
    for (name, contents) in files {
        std::fs::write(loose.path().join(name), contents).unwrap();
    }
    seven_zip(loose.path(), &folder.join("v03.cb7"));
    let whole = rar5(&files);
    let page = whole.windows(4).position(|w| w == b"IHDR").unwrap();
    std::fs::write(folder.join("v04.cbr"), &whole[..page + 6]).unwrap();
    let (pool, library) = library(LibraryKind::Comics, root).await;
    super::super::scan(&pool, &library).await.unwrap();
    for name in ["v01.cbr", "v02.cbr", "v03.cb7"] {
        let pages = pages_of(&pool, &format!("Some Manga/{name}")).await;
        let names: Vec<(&str, bool)> = pages.iter().map(|p| (p.0.as_str(), p.2)).collect();
        assert_eq!(names, [("p2.png", false), ("p10.png", true)], "{name}");
        let credits = credits_of(&pool, &format!("Some Manga/{name}")).await;
        assert_eq!(credits[0].1, "Mangaka", "{name}");
    }
    let rows = editions_of(&pool).await;
    let why = rows[3].3.as_deref().unwrap();
    assert!(why.starts_with("it's damaged"), "{why}");

    // One listed when nothing here could unpack it is read as soon as something can.
    sqlx::query("UPDATE book_editions SET read_error = ? WHERE rel_path LIKE '%v01.cbr'")
        .bind(NO_UNPACKER)
        .execute(&pool)
        .await
        .unwrap();
    super::super::scan(&pool, &library).await.unwrap();
    assert_eq!(editions_of(&pool).await[0].3, None);
}
