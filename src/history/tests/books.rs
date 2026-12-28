use super::*;

async fn wanted(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at) VALUES
             (1, 'book', 'Emma', 'Jane Austen', 'name:janeaustenemma', 1, 0),
             (2, 'audiobook', 'Emma', 'Jane Austen', 'name:janeaustenemma', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at)
             VALUES (1, 'Harbour Lights', 'harbourlights', 1, 1, 'all', 1, 0);",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// A search, a grab, an import and a failure for the book and for the comic; `t` is now.
async fn happenings(pool: &SqlitePool, t: i64) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO searches (id, wanted_book_id, searched_at, indexers, soulseek) VALUES
             (1, 1, {t}, '[{{\"results\": 2}}, {{\"results\": 1}}]', '{{\"results\": 4}}');
         INSERT INTO searches (id, wanted_comic_id, searched_at, indexers) VALUES
             (2, 1, {t} + 1, '[{{\"results\": 5}}]');
         INSERT INTO downloads (id, infohash, title, wanted_book_id, wanted_comic_id, decision,
                 state, added_at, updated_at) VALUES
             (1, lower(hex(randomblob(20))), 'Emma EPUB', 1, NULL, '{{}}', 'downloading',
              {t} + 2, {t} + 2),
             (2, lower(hex(randomblob(20))), 'Harbour Lights v01', NULL, 1, '{{}}', 'downloading',
              {t} + 3, {t} + 3);
         UPDATE downloads SET state = 'imported', updated_at = {t} + 4 WHERE id = 1;
         UPDATE downloads SET state = 'failed', message = 'no pages', updated_at = {t} + 5
             WHERE id = 2;"
    )))
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn books_and_comics_have_a_history_that_outlasts_being_taken_off() {
    let pool = setup().await;
    wanted(&pool).await;
    // Before now, when it's taken off.
    let t = crate::db::unix_now() - 100;
    happenings(&pool, t).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path) VALUES (5, 'books', 'books', '/b');
         INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
                 replaced_by, trashed_at, reason)
             VALUES (5, 'Emma.epub', '.melete-trash/1/Emma.epub', 1, 1, '', {t} + 6, 'wrong');
         INSERT INTO blocklist (title, source, added_at)
             VALUES ('harbour lights V01', 'torrent', {t} + 7);
         UPDATE downloads SET deluge_removed = 'kept_data', deluge_removed_at = {t} + 8
             WHERE id = 1;
         DELETE FROM wanted_comics WHERE id = 1;"
    )))
    .execute(&pool)
    .await
    .unwrap();

    let all = events(&pool, Service::Books).await;
    assert_eq!(
        kinds(&all),
        [
            "searched",
            "searched",
            "grabbed",
            "grabbed",
            "imported",
            "failed",
            "set_aside",
            "blocklisted",
            "removed_from_deluge",
            "taken_off",
        ]
    );
    assert_eq!(all[0].1, "Emma by Jane Austen");
    let comics = events(&pool, Service::Comics).await;
    assert_eq!(comics.len(), 5);
    assert!(comics.iter().all(|e| e.1 == "Harbour Lights"));

    // One book's own, the audiobook of it having none, and no comic by that id any more.
    let mut one = Filter {
        kind: None,
        wanted_id: Some(1),
    };
    let (total, page) = list(&pool, Service::Books, &one, 50, 0)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(total, 5);
    assert_eq!(page.last().unwrap().message.as_deref(), Some("7 results"));
    assert!(
        list(&pool, Service::Comics, &one, 50, 0)
            .await
            .unwrap()
            .is_none()
    );
    one.wanted_id = Some(2);
    let (total, _) = list(&pool, Service::Books, &one, 50, 0)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(total, 0);
    let past = searches(&pool, Service::Books, 1).await.unwrap().unwrap();
    assert_eq!(past.len(), 1);

    // Asked for again, its history goes on.
    sqlx::query(
        "INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at)
             VALUES (9, 'Harbour Lights', 'harbourlights', 1, 1, 'all', 1, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    one.wanted_id = Some(9);
    let (total, _) = list(&pool, Service::Comics, &one, 50, 0)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(total, 5);
    assert!(events(&pool, Service::Music).await.is_empty());
}

/// What the migration fills in from the searches and downloads made before it.
#[tokio::test]
async fn what_happened_before_there_was_a_history_is_filled_in() {
    let pool = setup().await;
    wanted(&pool).await;
    happenings(&pool, crate::db::unix_now()).await;
    let written = events(&pool, Service::Books).await;
    sqlx::query("DELETE FROM title_events")
        .execute(&pool)
        .await
        .unwrap();
    let migration = include_str!("../../../migrations/0495_book_history.sql");
    let (_, filling) = migration
        .split_once("-- What was recorded before there was a history for them")
        .unwrap();
    let (_, filling) = filling.split_once('\n').unwrap();
    sqlx::raw_sql(filling).execute(&pool).await.unwrap();
    let mut filled = events(&pool, Service::Books).await;
    let mut written = written;
    filled.sort();
    written.sort();
    assert_eq!(filled, written);
    let seven: i64 =
        sqlx::query_scalar("SELECT count(*) FROM title_events WHERE message = '7 results'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(seven, 1);
}
