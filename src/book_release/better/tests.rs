use super::super::{decide, formats_taken, rules, save, wanted_book, wanted_comic};
use super::*;
use crate::book_search::{Target, on_disk, still_missing};

/// A books library with a wanted Dune that download 1 brought as a PDF, and a comics library
/// with volumes 1 to 3 of a manga wanted in colour: 1 and 2 brought in black and white by
/// downloads 11 and 12, and 3 put there by hand. Upgrades are on.
async fn fixture() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    run(
        &pool,
        "INSERT INTO libraries (id, name, kind, path)
             VALUES (1, 'books', 'books', '/books'), (2, 'comics', 'comics', '/comics/');
         INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, colour, monitored, wants, follow_new,
             volumes_known, added_at)
             VALUES (7, 'Berserk', 'berserk', 1, 'colour', 1, 'all', 0, 3, 0);
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (40, 'name:dune', 'Dune', NULL, NULL, NULL),
                 (1, 'berserk1', 'Berserk 1', 1, '1', 1), (2, 'berserk2', 'Berserk 2', 1, '2', 2),
                 (3, 'berserk3', 'Berserk 3', 1, '3', 3);",
    )
    .await;
    edition(&pool, 40, 1, "Frank Herbert/Dune/Dune.pdf").await;
    download(&pool, 1, "wanted_book_id", 4, "{}").await;
    placed(&pool, 1, "/books/Frank Herbert/Dune/Dune.pdf").await;
    for volume in 1..=3 {
        edition(&pool, volume, 2, &format!("Berserk/Volume 0{volume}.cbz")).await;
    }
    for volume in 1..=2 {
        let decision =
            format!(r#"{{"fallback": true, "coloured": false, "volumes": ["{volume}"]}}"#);
        download(&pool, 10 + volume, "wanted_comic_id", 7, &decision).await;
        let path = format!("/comics/Berserk/Volume 0{volume}.cbz");
        placed(&pool, 10 + volume, &path).await;
    }
    set_upgrades(&pool, true, 0).await.unwrap();
    pool
}

async fn run(pool: &SqlitePool, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .unwrap();
}

async fn edition(pool: &SqlitePool, work: i64, library: i64, rel: &str) {
    let format = rel.rsplit_once('.').unwrap().1;
    run(
        pool,
        &format!(
            "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES ({library}, '{rel}', '{format}', 1, 1, 1, 1, 1, {work}, 'x')"
        ),
    )
    .await;
}

async fn download(pool: &SqlitePool, id: i64, column: &str, wanted: i64, decision: &str) {
    run(
        pool,
        &format!(
            "INSERT INTO downloads (id, infohash, title, {column}, decision, state, added_at,
                 updated_at)
             VALUES ({id}, lower(hex(randomblob(20))), 'x', {wanted}, '{decision}', 'imported',
                 0, 0)"
        ),
    )
    .await;
}

async fn placed(pool: &SqlitePool, download: i64, path: &str) {
    run(
        pool,
        &format!(
            "INSERT INTO placed_files (download_id, path, size, modified_ns)
             VALUES ({download}, '{path}', 1, 1000000000)"
        ),
    )
    .await;
}

const EPUB: &str = "Frank Herbert - Dune (1965) EPUB";
const PDF: &str = "Frank Herbert - Dune (1965) PDF";

#[tokio::test]
async fn an_ebook_here_as_a_pdf_is_looked_for_as_an_epub_only() {
    let pool = fixture().await;
    let rules = rules(&pool).await.unwrap();
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(dune.better.above, Some(1));
    assert!(decide(EPUB, &dune, &rules).accepted);
    assert_eq!(
        decide(PDF, &dune, &rules).reasons,
        ["the library has it in a format as good as PDF already"]
    );
    assert!(on_disk(&pool, Target::Book(4)).await.unwrap());
    assert!(still_missing(&pool, Target::Book(4)).await.unwrap());
    // What's fetched of a release holding both is the EPUB, and never the PDF again.
    assert_eq!(formats_taken(&pool, 4, 2, "book").await.unwrap(), ["EPUB"]);

    // Off, all is as it was: it's here, so it isn't looked for.
    set_upgrades(&pool, false, 1).await.unwrap();
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(dune.better, Better::default());
    assert!(!still_missing(&pool, Target::Book(4)).await.unwrap());
    let all = formats_taken(&pool, 4, 2, "book").await.unwrap();
    assert_eq!(all, ["EPUB", "PDF"]);

    // From the Internet Archive, only what its result said it is.
    download(&pool, 2, "wanted_book_id", 4, r#"{"format": "PDF"}"#).await;
    sqlx::raw_sql(
        r#"INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
               tv_search_params, source, kind, added_at)
           VALUES (9, 'Archive', 'https://archive.example', '', 1, '[]', '[]', '[]', 'melete',
               'archive', 0);
           UPDATE downloads SET indexer_id = 9 WHERE id = 2;"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(formats_taken(&pool, 4, 2, "book").await.unwrap(), ["PDF"]);
}

#[tokio::test]
async fn an_ebook_that_cant_be_better_or_melete_didnt_bring_isnt_looked_for() {
    for change in [
        // Put there by hand, or a second copy was.
        "DELETE FROM placed_files WHERE download_id = 1",
        "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (1, 'old/Dune.pdf', 'pdf', 1, 1, 1, 1, 1, 40, 'x')",
        // Swapped for another file by hand under the same name.
        "UPDATE book_editions SET size = 2 WHERE library_id = 1",
        // Brought home unchecked, so what it is can't be told.
        "UPDATE downloads SET import_anyway = 1 WHERE id = 1",
        // A file of another work has the EPUB's name.
        "INSERT INTO book_works (id, key, title) VALUES (99, 'other', 'Other');
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (1, 'Frank Herbert/Dune/Dune.epub', 'epub', 1, 1, 1, 1, 1, 99, 'x')",
        // Brought for another wanted book, or by a download that isn't done.
        "UPDATE downloads SET wanted_book_id = NULL, wanted_comic_id = 7 WHERE id = 1",
        "UPDATE downloads SET state = 'failed' WHERE id = 1",
        // Nothing ranks above it.
        r#"INSERT INTO book_release_rules (id, rules, updated_at) VALUES (1,
             '{"books":["PDF","EPUB"],"audiobooks":["M4B"],"comics":["CBZ"],"colour_fallback":true}', 0)"#,
        // The EPUB was brought before, and was taken away since.
        "INSERT INTO downloads (id, infohash, title, wanted_book_id, decision, state, added_at,
             updated_at) VALUES (2, lower(hex(randomblob(20))), 'x', 4, '{}', 'imported', 0, 0);
         INSERT INTO placed_files (download_id, path, size, modified_ns)
             VALUES (2, '/books/Frank Herbert/Dune/Dune.epub', 1, 1)",
    ] {
        let pool = fixture().await;
        run(&pool, change).await;
        let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
        assert_eq!(dune.better.above, None, "{change}");
        assert!(
            !still_missing(&pool, Target::Book(4)).await.unwrap(),
            "{change}"
        );
    }
    // One with nothing here is missing, not upgraded: any format will do.
    let pool = fixture().await;
    run(&pool, "UPDATE book_editions SET missing_since = 1").await;
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(dune.better.above, None);
    assert!(still_missing(&pool, Target::Book(4)).await.unwrap());
}

#[tokio::test]
async fn a_download_resumed_after_placing_its_file_still_asks_for_its_own_format() {
    let pool = fixture().await;
    download(&pool, 2, "wanted_book_id", 4, "{}").await;
    run(
        &pool,
        "UPDATE downloads SET state = 'transferring' WHERE id = 2",
    )
    .await;
    placed(&pool, 2, "/books/Frank Herbert/Dune/Dune.epub").await;
    edition(&pool, 40, 1, "Frank Herbert/Dune/Dune.epub").await;
    assert_eq!(formats_taken(&pool, 4, 2, "book").await.unwrap(), ["EPUB"]);
}

#[tokio::test]
async fn an_audiobook_isnt_upgraded() {
    let pool = fixture().await;
    run(
        &pool,
        "UPDATE wanted_books SET kind = 'audiobook';
         UPDATE libraries SET kind = 'audiobooks' WHERE id = 1;
         UPDATE book_editions SET format = 'mp3' WHERE library_id = 1",
    )
    .await;
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(dune.better, Better::default());
    assert!(!still_missing(&pool, Target::Book(4)).await.unwrap());
}

#[tokio::test]
async fn volumes_taken_in_black_and_white_are_looked_for_in_colour() {
    let pool = fixture().await;
    let rules = Rules {
        colour_fallback: true,
        ..Rules::default()
    };
    save(&pool, &rules, 0).await.unwrap();
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert_eq!(berserk.have, [1.0, 2.0, 3.0]);
    assert_eq!(berserk.better.volumes, [1.0, 2.0]);
    let coloured = decide("Berserk v01-03 (Full Color) (CBZ)", &berserk, &rules);
    assert!(coloured.accepted);
    assert_eq!(coloured.volumes, ["1", "2"], "3 wasn't Melete's");
    let plain = decide("Berserk v01-03 (CBZ)", &berserk, &rules);
    assert!(!plain.accepted, "{:?}", plain.reasons);
    assert!(on_disk(&pool, Target::Comic(7)).await.unwrap());
    assert!(still_missing(&pool, Target::Comic(7)).await.unwrap());

    // One a coloured download brought before isn't looked for again, whether it's here or not.
    let brought = r#"{"fallback": false, "coloured": true, "volumes": ["1"]}"#;
    download(&pool, 13, "wanted_comic_id", 7, brought).await;
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert_eq!(berserk.better.volumes, [2.0]);

    for change in [
        "UPDATE wanted_comics SET colour = 'either'",
        "UPDATE book_upgrades SET enabled = 0",
        "DELETE FROM placed_files",
        "UPDATE book_editions SET size = 2",
        "UPDATE downloads SET import_anyway = 1",
        // Only later volumes are asked for now.
        "UPDATE wanted_comics SET wants = 'from', from_volume = '3', from_order = 3",
    ] {
        let pool = fixture().await;
        run(&pool, change).await;
        let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
        assert!(!berserk.better.wanted(), "{change}");
        assert!(
            !still_missing(&pool, Target::Comic(7)).await.unwrap(),
            "{change}"
        );
    }
}

#[tokio::test]
async fn a_better_copy_is_looked_for_in_the_language_of_the_one_here() {
    let pool = fixture().await;
    let rules = rules(&pool).await.unwrap();
    let french = "Frank Herbert - Dune (1965) French EPUB";
    let coloured = "Berserk v01-02 (Full Color) French (CBZ)";
    // No language was asked for, and the copies here say none: they're taken as English.
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert!(!decide(french, &dune, &rules).accepted);
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert!(!decide(coloured, &berserk, &rules).accepted);

    run(
        &pool,
        "UPDATE downloads SET title = 'Frank Herbert - Dune French PDF' WHERE id = 1;
         UPDATE book_editions SET language = 'fr-FR' WHERE library_id = 2",
    )
    .await;
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert!(decide(french, &dune, &rules).accepted);
    assert!(!decide(EPUB, &dune, &rules).accepted);
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert!(decide(coloured, &berserk, &rules).accepted);

    // The file says one and its release another: neither is believed.
    run(&pool, "UPDATE book_editions SET language = 'de'").await;
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(dune.better, Better::default());
}
