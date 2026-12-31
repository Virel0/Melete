use super::*;
use crate::db;

/// A books and a comics library; Dune (a book) and Berserk (a series of two volumes) wanted.
async fn fixture() -> SqlitePool {
    let pool = db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'books', 'books', '/b'),
             (2, 'comics', 'comics', '/c');
         INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at,
             volumes_known) VALUES (7, 'Berserk', 'berserk', 1, 1, 'all', 0, 0, 2);
         INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
             tv_search_params, source, added_at)
             VALUES (1, 'One', 'http://one', 'k', 1, '[7020]', '[]', '[]', 'melete', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// A search made for `column` = `id`, with how the indexer answered and what it decided.
async fn searched(pool: &SqlitePool, column: &str, id: i64, error: Option<&str>, found: &[bool]) {
    let indexers = serde_json::json!([
        { "indexer_id": 1, "name": "One", "results": found.len(), "error": error }
    ]);
    let search: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "INSERT INTO searches ({column}, searched_at, indexers) VALUES (?, 0, ?) RETURNING id"
    )))
    .bind(id)
    .bind(indexers.to_string())
    .fetch_one(pool)
    .await
    .unwrap();
    for accepted in found {
        sqlx::query(
            "INSERT INTO release_decisions (search_id, indexer_id, title, accepted, decision)
             VALUES (?, 1, 'a release', ?, '{}')",
        )
        .bind(search)
        .bind(accepted)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn book(pool: &SqlitePool) -> Progress {
    of_book(pool, Target::Book(4)).await.unwrap().unwrap()
}

async fn download(pool: &SqlitePool, column: &str, id: i64, state: &str, message: &str) {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO downloads (infohash, title, {column}, decision, state, progress, message,
             added_at, updated_at)
         VALUES (lower(hex(randomblob(20))), 'a.release', ?, '{{}}', ?, 12.5, ?, 0, ?)"
    )))
    .bind(id)
    .bind(state)
    .bind(message)
    .bind(unix_now())
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_books_message_says_how_its_search_went() {
    let pool = fixture().await;
    let message = async || {
        let now = book(&pool).await;
        assert_eq!(now.step, Step::Searching);
        now.message.unwrap()
    };
    assert!(message().await.contains("downloads are turned off"));
    let col = "wanted_book_id";
    let none = Some("it has no ebook categories");
    searched(&pool, col, 4, none, &[]).await;
    assert_eq!(
        message().await,
        "no indexer that's set up has ebook categories, so it can't be found"
    );
    searched(&pool, col, 4, Some("the indexer timed out"), &[]).await;
    let said = message().await;
    assert!(said.contains("no answer from any indexer"), "{said}");
    // It's shown to people who aren't admins.
    assert!(!said.contains("One") && !said.contains("timed out"));
    searched(&pool, col, 4, None, &[]).await;
    assert!(message().await.contains("nothing was found"));
    searched(&pool, col, 4, None, &[false, false]).await;
    assert!(message().await.contains("none of the 2 results fit"));
    searched(&pool, col, 4, None, &[false, true]).await;
    assert!(message().await.contains("couldn't be fetched"));
}

#[tokio::test]
async fn a_book_goes_from_downloading_to_the_library() {
    let pool = fixture().await;
    download(&pool, "wanted_book_id", 4, "failed", "no space").await;
    let now = book(&pool).await;
    assert_eq!(now.step, Step::Searching);
    assert_eq!(
        now.message.as_deref(),
        Some("the last try failed: no space")
    );

    let health = async || {
        let all = crate::admin_health::check(&pool).await.unwrap().areas;
        let books = all.iter().find(|a| a.area == "books").unwrap();
        books.findings.iter().any(|f| f.code == "downloads_failed")
    };
    assert!(health().await);

    download(&pool, "wanted_book_id", 4, "downloading", "Downloading").await;
    let now = book(&pool).await;
    assert_eq!((now.kind, now.step), ("book", Step::Downloading));
    assert_eq!(now.title, "Dune by Frank Herbert");
    assert_eq!(now.percent, Some(12.5));
    // The list of what's on the move names it by its title too.
    let list = list(&pool).await.unwrap();
    assert_eq!(list[0].title, "Dune by Frank Herbert");
    assert_eq!(list[0].kind, "download");

    sqlx::query(
        "UPDATE downloads SET state = 'imported', completed_at = 1 WHERE state = 'downloading'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(book(&pool).await.step, Step::InLibrary);
    // The earlier failure is behind it, for admins' health too.
    let list = super::super::list(&pool).await.unwrap();
    assert!(list.iter().all(|p| p.step != Step::Failed), "{list:?}");
    assert!(!health().await);
}

#[tokio::test]
async fn a_series_is_there_once_every_volume_is() {
    let pool = fixture().await;
    let series = async || of_book(&pool, Target::Comic(7)).await.unwrap().unwrap();
    let add = async |volume: i64| {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT OR IGNORE INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
             INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
                 VALUES ({volume}, 'series:berserk␟{volume}', 'Berserk {volume}', 1, '{volume}', {volume});
             INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
                 VALUES (2, 'Berserk/{volume}.cbz', 'cbz', 1, 0, 1, 1, 1, {volume}, 'Berserk {volume}');"
        )))
        .execute(&pool)
        .await
        .unwrap();
    };
    add(1).await;
    // One volume's import doesn't finish the series.
    download(&pool, "wanted_comic_id", 7, "imported", "in the library").await;
    let now = series().await;
    assert_eq!((now.kind, now.step), ("comic", Step::Searching));
    let said = now.message.unwrap();
    assert!(said.starts_with("1 volume is here; "), "{said}");
    add(2).await;
    assert_eq!(series().await.step, Step::InLibrary);

    sqlx::query("UPDATE wanted_comics SET monitored = 0, volumes_known = 3")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(series().await.step, Step::Wanted);
    assert!(of_book(&pool, Target::Comic(99)).await.unwrap().is_none());
}

#[tokio::test]
async fn a_book_just_wanted_is_being_searched_for() {
    let pool = fixture().await;
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_DOWNLOADS', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let wanted_since = async |at: i64| {
        sqlx::query("UPDATE wanted_books SET added_at = ? WHERE id = 4")
            .bind(at)
            .execute(&pool)
            .await
            .unwrap();
        book(&pool).await.message.unwrap()
    };
    assert_eq!(
        wanted_since(unix_now() - 30).await,
        "searching for it now",
        "its search is kept only once every indexer has answered"
    );
    assert_eq!(
        wanted_since(unix_now() - 3600).await,
        "waiting for its first search"
    );
}
