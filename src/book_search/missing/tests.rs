use super::*;

/// Wanted books and comics, some in a library or on their way.
async fn wanted(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'books', 'books', '/b'),
             (2, 'audiobooks', 'audiobooks', '/a'), (3, 'comics', 'comics', '/c');
         INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at) VALUES
             (4, 'book', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 0),
             (5, 'audiobook', 'Dune', 'Frank Herbert', 'name:frank herbert␟dune', 1, 1),
             (6, 'book', 'Emma', 'Jane Austen', 'name:jane austen␟emma', 1, 2),
             (7, 'book', 'Persuasion', 'Jane Austen', 'name:jane austen␟persuasion', 0, 3),
             (8, 'book', 'Middlemarch', 'George Eliot', 'name:george eliot␟middlemarch', 1, 4);
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk'),
             (2, 'monster', 'Monster'), (3, 'pluto', 'Pluto');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'name:frank herbert␟dune', 'Dune', NULL, NULL, NULL),
             (2, 'name:jane austen␟emma', 'Emma', NULL, NULL, NULL),
             (3, 'series:berserk␟1', 'Berserk 1', 1, '1', 1),
             (4, 'series:monster␟1', 'Monster 1', 2, '1', 1),
             (5, 'series:pluto␟1', 'Pluto 1', 3, '1', 1),
             (6, 'series:pluto␟2', 'Pluto 2', 3, '2', 2);
         -- Dune is in the audiobooks library only; Emma in the books library.
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (2, 'Frank Herbert/Dune/Dune.m4b', 'm4b', 1, 0, 1, 1, 1, 1, 'Dune'),
             (1, 'Jane Austen/Emma/Emma.epub', 'epub', 1, 0, 1, 1, 1, 2, 'Emma'),
             (3, 'Berserk/1.cbz', 'cbz', 1, 0, 1, 1, 1, 3, 'Berserk 1'),
             (3, 'Monster/1.cbz', 'cbz', 1, 0, 1, 1, 1, 4, 'Monster 1'),
             (3, 'Pluto/1.cbz', 'cbz', 1, 0, 1, 1, 1, 5, 'Pluto 1'),
             (3, 'Pluto/2.cbz', 'cbz', 1, 0, 1, 1, 1, 6, 'Pluto 2');
         INSERT INTO mangaupdates_series (id, title, volumes, complete, details_at, seen_at)
             VALUES (30, 'Pluto', 2, 1, 0, 0), (31, 'Monster', 18, 1, 0, 0);
         -- Berserk: volumes 1 and 2 asked for, 1 here. Monster: all, 1 here, but how many
         -- there are isn't known to it. Pluto: all of its 2, both here. Vagabond: all, none
         -- here.
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
             added_at, mu_series_id, volumes_known) VALUES
             (10, 'Berserk', 'berserk', 1, 1, 'listed', 0, 10, NULL, NULL),
             (11, 'Monster', 'monster', 1, 1, 'all', 1, 11, NULL, NULL),
             (12, 'Pluto', 'pluto', 1, 1, 'all', 0, 12, 30, 2),
             (13, 'Vagabond', 'vagabond', 1, 1, 'all', 1, 13, NULL, NULL);
         INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES
             (10, '1', 1), (10, '2', 2);
         -- Middlemarch is on its way.
         INSERT INTO downloads (infohash, title, wanted_book_id, decision, state, added_at,
             updated_at)
         VALUES ('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'George Eliot - Middlemarch EPUB', 8,
             '{}', 'downloading', 0, 0);",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn missing_books_are_those_no_library_of_their_kind_has_and_comics_those_lacking_a_volume() {
    let pool = crate::db::open_in_memory().await;
    wanted(&pool).await;

    let found = missing(&pool).await.unwrap();
    assert_eq!(
        found,
        [
            (Target::Book(4), "Dune by Frank Herbert".to_owned()),
            (Target::Comic(10), "Berserk".to_owned()),
            (Target::Comic(13), "Vagabond".to_owned()),
        ]
    );
    // Monster's count becomes known: 17 of its 18 volumes are missing.
    sqlx::query("UPDATE wanted_comics SET mu_series_id = 31 WHERE id = 11")
        .execute(&pool)
        .await
        .unwrap();
    assert!(still_missing(&pool, Target::Comic(11)).await.unwrap());
    // Berserk's volume 2 comes in, and its search is no longer missing.
    sqlx::raw_sql(
        "INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (7, 'series:berserk␟2', 'Berserk 2', 1, '2', 2);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (3, 'Berserk/2.cbz', 'cbz', 1, 0, 1, 1, 1, 7, 'Berserk 2');",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(!still_missing(&pool, Target::Comic(10)).await.unwrap());
    // Unmonitored, it isn't missing either.
    sqlx::query("UPDATE wanted_comics SET monitored = 0 WHERE id = 13")
        .execute(&pool)
        .await
        .unwrap();
    assert!(!still_missing(&pool, Target::Comic(13)).await.unwrap());
}

#[tokio::test]
async fn a_followed_comic_wants_the_new_volumes_mangaupdates_lists() {
    let pool = crate::db::open_in_memory().await;
    // Berserk (MangaUpdates' series 1) had 39 volumes when volumes 3 and 4 were asked for,
    // following new ones; Short One (series 3) doesn't follow, and its count wasn't known.
    sqlx::raw_sql(
        "INSERT INTO mangaupdates_series (id, title, volumes, complete, details_at, seen_at)
             VALUES (1, 'Berserk', 39, 0, 0, 0), (3, 'Short One', 2, 1, 0, 0);
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
             added_at, mu_series_id, volumes_known) VALUES
             (10, 'Berserk', 'berserk', 1, 1, 'listed', 1, 0, 1, 39),
             (11, 'Short One', 'short one', 1, 1, 'all', 0, 0, 3, NULL);
         INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES
             (10, '3', 3), (10, '4', 4);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (client, log) = crate::mangaupdates::testing::start().await;

    follow_new_volumes(&pool, Some(&client)).await.unwrap();

    // Only the followed series' page is read; it now has 41 volumes.
    assert_eq!(*log.lock().unwrap(), ["series 1"]);
    let (berserk, count) = book_release::comic_with_count(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(count, Some(41));
    assert_eq!(
        berserk.wants,
        book_release::Wants::Listed(vec![3.0, 4.0, 40.0, 41.0])
    );
    // Short One keeps the count it has once known, and wants only those volumes.
    let short = book_release::wanted_comic(&pool, 11)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(short.wants, book_release::Wants::Listed(vec![1.0, 2.0]));

    // Read again within the week, nothing is asked.
    follow_new_volumes(&pool, Some(&client)).await.unwrap();
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn release_names_stand_for_the_count_while_mangaupdates_gives_none() {
    let pool = crate::db::open_in_memory().await;
    wanted(&pool).await;
    // Monster wants all of it and has volume 1; how many there are isn't known.
    assert!(!still_missing(&pool, Target::Comic(11)).await.unwrap());
    let monster = book_release::wanted_comic(&pool, 11)
        .await
        .unwrap()
        .unwrap();
    let names = [
        "Monster v05 (Digital)",
        "Monster Perfect Edition v09",
        "[X] Monster v12",
    ];
    assert!(see_volumes(&pool, 11, &monster, &names).await.unwrap());
    assert!(
        still_missing(&pool, Target::Comic(11)).await.unwrap(),
        "volumes 2 to 5 are out and missing"
    );
    let seen: (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT volumes_seen, volumes_known FROM wanted_comics WHERE id = 11")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(seen, (Some(5), None), "all of it wants no line drawn");
    assert!(
        !see_volumes(&pool, 11, &monster, &["Monster v03"])
            .await
            .unwrap(),
        "an earlier volume changes nothing"
    );
}

#[tokio::test]
async fn a_followed_comic_wanting_some_volumes_takes_those_after_the_first_seen() {
    let pool = crate::db::open_in_memory().await;
    wanted(&pool).await;
    // Berserk asked for volumes 1 and 2, and new ones.
    sqlx::query("UPDATE wanted_comics SET follow_new = 1 WHERE id = 10")
        .execute(&pool)
        .await
        .unwrap();
    let rules = book_release::Rules::default();
    let berserk = book_release::wanted_comic(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    assert!(
        see_volumes(&pool, 10, &berserk, &["Berserk v40"])
            .await
            .unwrap()
    );
    let berserk = book_release::wanted_comic(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(berserk.wants, book_release::Wants::Listed(vec![1.0, 2.0]));
    assert!(!book_release::decide("Berserk v40", &berserk, &rules).accepted);

    // Volume 41 comes out after it: it's new, so it's wanted.
    assert!(
        see_volumes(&pool, 10, &berserk, &["Berserk v41"])
            .await
            .unwrap()
    );
    let berserk = book_release::wanted_comic(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        berserk.wants,
        book_release::Wants::Listed(vec![1.0, 2.0, 41.0])
    );
    assert!(book_release::decide("Berserk v41", &berserk, &rules).accepted);

    // One that doesn't follow new volumes draws no line.
    let pool = crate::db::open_in_memory().await;
    wanted(&pool).await;
    let berserk = book_release::wanted_comic(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    see_volumes(&pool, 10, &berserk, &["Berserk v40"])
        .await
        .unwrap();
    see_volumes(&pool, 10, &berserk, &["Berserk v41"])
        .await
        .unwrap();
    let berserk = book_release::wanted_comic(&pool, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(berserk.wants, book_release::Wants::Listed(vec![1.0, 2.0]));
}
