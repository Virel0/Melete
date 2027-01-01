use super::*;
use crate::open_library::testing;

async fn run(pool: &SqlitePool, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .unwrap();
}

/// Adds work `id`, a file of it in library `library`, and its author.
async fn book(pool: &SqlitePool, id: i64, library: i64, title: &str, author: &str) {
    let person = fold(author);
    run(
        pool,
        &format!(
            "INSERT INTO book_works (id, key, title) VALUES ({id}, 'work {id}', '{title}');
             INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
                 VALUES ({id}, {library}, '{id}.epub', 'epub', 1, 1, 1, 1, 1, {id}, '{title}');
             INSERT INTO book_people (key, name) VALUES ('{person}', '{author}')
                 ON CONFLICT DO NOTHING;
             INSERT INTO book_credits (edition_id, person_id, role, position)
                 SELECT {id}, id, 'author', 0 FROM book_people WHERE key = '{person}';"
        ),
    )
    .await;
}

/// Each work's series, number and where they're from.
async fn series(pool: &SqlitePool) -> Vec<(i64, String)> {
    sqlx::query_as(
        "SELECT w.id, concat_ws(' ', s.name, w.series_number, w.series_from)
         FROM book_works w LEFT JOIN book_series s ON s.id = w.series_id ORDER BY w.id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn library() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    run(
        &pool,
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'books', 'books', '/books'),
             (2, 'comics', 'comics', '/comics'), (3, 'audio', 'audiobooks', '/audio');",
    )
    .await;
    pool
}

#[tokio::test]
async fn books_are_together_by_their_titles_as_they_come_and_go() {
    let pool = library().await;
    book(
        &pool,
        1,
        1,
        "Harry Potter and the Goblet of Fire",
        "J. K. Rowling",
    )
    .await;
    assert_eq!(regroup(&pool).await.unwrap(), 0, "one book is no series");
    book(
        &pool,
        2,
        3,
        "Harry Potter and the Cursed Child",
        "J.K. Rowling",
    )
    .await;
    book(&pool, 3, 2, "Harry Potter and the Comic", "J. K. Rowling").await;
    assert_eq!(regroup(&pool).await.unwrap(), 2);
    let both = [
        (1, "Harry Potter titles".to_owned()),
        (2, "Harry Potter titles".to_owned()),
        (3, String::new()),
    ];
    assert_eq!(series(&pool).await, both, "a comic goes by its own file");
    assert_eq!(regroup(&pool).await.unwrap(), 0, "worked out already");

    // The other one gone, it's alone again.
    run(
        &pool,
        "UPDATE book_editions SET missing_since = 5 WHERE id = 2",
    )
    .await;
    regroup(&pool).await.unwrap();
    assert_eq!(series(&pool).await[0].1, "");
}

#[tokio::test]
async fn a_series_a_file_names_is_never_changed_and_gathers_the_others() {
    let pool = library().await;
    book(&pool, 1, 1, "The Final Empire", "Brandon Sanderson").await;
    book(
        &pool,
        2,
        1,
        "The Well of Ascension (Mistborn 2)",
        "Brandon Sanderson",
    )
    .await;
    run(
        &pool,
        "INSERT INTO book_series (id, key, name) VALUES (1, 'themistborntrilogy',
             'The Mistborn Trilogy');
         UPDATE book_works SET series_id = 1, series_number = '1', series_order = 1 WHERE id = 1;
         INSERT INTO book_series_lookups (work_id, title, author, series, number, fetched_at)
             VALUES (1, 'x', 'x', 'Cosmere', '9', 0);",
    )
    .await;
    regroup(&pool).await.unwrap();
    let expected = [
        (1, "The Mistborn Trilogy 1".to_owned()),
        (2, "The Mistborn Trilogy 2 titles".to_owned()),
    ];
    assert_eq!(series(&pool).await, expected);

    // Open Library's word comes before the title's, under the name the file gave the series.
    run(
        &pool,
        "INSERT INTO book_series_lookups (work_id, title, author, series, number, fetched_at)
             VALUES (2, 'x', 'x', 'Mistborn', '2.0', 0);",
    )
    .await;
    regroup(&pool).await.unwrap();
    assert_eq!(
        series(&pool).await[1].1,
        "The Mistborn Trilogy 2 open_library"
    );
}

#[tokio::test]
async fn two_names_for_one_series_dont_split_it() {
    let pool = library().await;
    for (id, title) in [
        (1, "The Final Empire"),
        (2, "The Hero of Ages"),
        (3, "The Well of Ascension (Mistborn 2)"),
    ] {
        book(&pool, id, 1, title, "Brandon Sanderson").await;
    }
    run(
        &pool,
        "INSERT INTO book_series_lookups (work_id, title, author, series, number, fetched_at)
             VALUES (1, 'x', 'x', 'The Mistborn Trilogy', '1', 0), (2, 'x', 'x', 'Mistborn', '3', 0);",
    )
    .await;
    regroup(&pool).await.unwrap();
    let expected = [
        (1, "The Mistborn Trilogy 1 open_library".to_owned()),
        (2, "The Mistborn Trilogy 3 open_library".to_owned()),
        (3, "The Mistborn Trilogy 2 titles".to_owned()),
    ];
    assert_eq!(series(&pool).await, expected);
    assert_eq!(regroup(&pool).await.unwrap(), 0, "settled");

    // What was found for a book whose own file names a series says nothing of another's name.
    run(
        &pool,
        "INSERT INTO book_series (id, key, name) VALUES (90, 'cosmere', 'Cosmere');
         UPDATE book_works SET series_id = 90, series_number = NULL, series_from = NULL
             WHERE id = 1;",
    )
    .await;
    regroup(&pool).await.unwrap();
    assert_eq!(series(&pool).await[1].1, "Mistborn 3 open_library");
}

#[tokio::test]
async fn open_library_is_asked_once_about_each_book_and_only_when_its_on() {
    let pool = library().await;
    let (client, log) = testing::start().await;
    book(&pool, 1, 1, "Dune Messiah: A Novel", "Frank Herbert").await;
    book(&pool, 2, 1, "Salt Roads", "A. Rowe").await;
    book(&pool, 3, 2, "A Comic", "A. Rowe").await;
    book(&pool, 4, 1, "Named Already", "A. Rowe").await;
    run(
        &pool,
        "INSERT INTO book_series (id, key, name) VALUES (1, 'named', 'Named');
         UPDATE book_works SET series_id = 1 WHERE id = 4;",
    )
    .await;
    let look = |now| look_up(&pool, &client, now, Duration::ZERO);
    let set = |name: &'static str| {
        let sql =
            format!("INSERT INTO settings (name, value, updated_at) VALUES ('{name}', 'on', 0)");
        let pool = pool.clone();
        async move { run(&pool, &sql).await }
    };
    // Finding books there doesn't send the library's; and this alone isn't enough.
    set("MELETE_OPEN_LIBRARY").await;
    assert_eq!(look(0).await.unwrap(), Looked::default());
    run(&pool, "DELETE FROM settings").await;
    set("MELETE_OPEN_LIBRARY_SERIES").await;
    assert_eq!(look(0).await.unwrap(), Looked::default());
    assert!(log.lock().unwrap().is_empty(), "nothing left the server");

    set("MELETE_OPEN_LIBRARY").await;
    let found = Looked {
        looked_up: 2,
        found: 1,
        failed: 0,
    };
    assert_eq!(look(0).await.unwrap(), found);
    let asked: Vec<String> = log
        .lock()
        .unwrap()
        .drain(..)
        .map(|q| format!("{} by {}", q["title"], q["author"]))
        .collect();
    assert_eq!(
        asked,
        ["Dune Messiah by Frank Herbert", "Salt Roads by A. Rowe"]
    );
    regroup(&pool).await.unwrap();
    assert_eq!(series(&pool).await[0].1, "Dune 2 open_library");

    // Kept: asked about again only once a none is old, or the book is called something else.
    assert_eq!(look(NONE_FOR).await.unwrap(), Looked::default());
    assert_eq!(look(NONE_FOR + 1).await.unwrap().looked_up, 1);
    run(&pool, "UPDATE book_works SET title = 'Dune' WHERE id = 1").await;
    log.lock().unwrap().clear();
    assert_eq!(look(NONE_FOR + 2).await.unwrap().looked_up, 1);
    assert_eq!(log.lock().unwrap()[0]["title"], "Dune");
}
