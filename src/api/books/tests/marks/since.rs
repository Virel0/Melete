//! What a device is told changed since its cursor: in order, once, deletions too, and what it does
//! when the cursor can't be carried on from.

use super::*;

#[tokio::test]
async fn a_cursor_gives_what_changed_since_in_every_book_with_deletions() {
    let (app, token, pool, ..) = book().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (9, 'comics', 'comics', '/c');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, pages)
             SELECT 9, 9, 'v01.cbz', 'cbz', 1, 1, 1, 1, 1, work_id, 'Comic', 1
             FROM book_editions WHERE id = 1;
         INSERT INTO book_pages (edition_id, number, name, width, height)
             VALUES (9, 0, '1.jpg', 10, 15);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let marks = vec![
        bookmark(1, 1_000),
        highlight(2, 1_000),
        page_bookmark(3, "9", "p000.jpg"),
    ];
    sent(&app, &token, marks).await;
    let (marks, cursor) = since(&app, &token, None).await;
    assert_eq!(ids(&marks), [id(1), id(2), id(3)]);
    // An old time doesn't hide a change: the order is the server's.
    one(&app, &token, bookmark(4, 1)).await;
    one(&app, &token, deletion(1, 2_000)).await;
    one(
        &app,
        &token,
        with(highlight(2, 2_000), "colour", json!("blue")),
    )
    .await;
    let (marks, next) = since(&app, &token, Some(&cursor)).await;
    assert_eq!(ids(&marks), [id(4), id(1), id(2)]);
    assert_eq!(
        (&marks[1]["deleted"], &marks[2]["colour"]),
        (&json!(true), &json!("blue"))
    );
    // Asking again with the old cursor gives the same, so an answer lost is no loss.
    assert_eq!(since(&app, &token, Some(&cursor)).await, (marks, next));
}

#[tokio::test]
async fn changes_come_a_page_at_a_time() {
    let (app, token, ..) = book().await;
    sent(&app, &token, (1..=5).map(|n| bookmark(n, 1_000)).collect()).await;
    let mut seen = Vec::new();
    let mut uri = format!("{MARKS}?limit=2");
    let mut pages = 0;
    loop {
        let (status, body) = get(&app, &token, &uri).await;
        assert_eq!(status, StatusCode::OK);
        seen.extend(ids(body["marks"].as_array().unwrap()));
        pages += 1;
        if body["more"] == false {
            break;
        }
        uri = format!("{MARKS}?limit=2&since={}", body["cursor"].as_str().unwrap());
    }
    assert_eq!(pages, 3);
    assert_eq!(seen, (1..=5).map(id).collect::<Vec<_>>());
    for bad in [
        "limit=0",
        "limit=501",
        "limit=x",
        "since=",
        "since=5.0",
        "since=-1.0",
        "since=a.b",
    ] {
        let (status, _) = get(&app, &token, &format!("{MARKS}?{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn a_device_away_longer_than_deletions_are_kept_starts_over() {
    let (app, token, pool, ..) = book().await;
    sent(
        &app,
        &token,
        vec![bookmark(1, 1_000), bookmark(2, 1_000), bookmark(3, 1_000)],
    )
    .await;
    let (_, away) = since(&app, &token, None).await;
    one(&app, &token, deletion(1, 2_000)).await;
    let (_, heard) = since(&app, &token, Some(&away)).await;
    let age = async |by: i64| {
        sqlx::query("UPDATE book_marks SET deleted_at = ? WHERE deleted_at IS NOT NULL")
            .bind(crate::db::now_ms() - by)
            .execute(&pool)
            .await
            .unwrap();
        // Old deletions are forgotten as marks are sent.
        one(&app, &token, bookmark(2, 1_000)).await;
    };
    // Kept for as long as is said.
    age(KEPT_DELETED_MS - 60_000).await;
    assert_eq!(ids(&since(&app, &token, Some(&away)).await.0), [id(1)]);
    age(KEPT_DELETED_MS + 60_000).await;
    let (status, body) = get(&app, &token, &format!("{MARKS}?since={away}")).await;
    assert_eq!(status, StatusCode::GONE);
    assert_eq!(body["reason"], "cursor_too_old");
    // One that heard of it carries on.
    assert_eq!(since(&app, &token, Some(&heard)).await.0, [] as [Value; 0]);
    // Starting over gives what's there now, and a cursor that works from its first page on,
    // though the marks there were numbered before the deletion forgotten.
    let (_, first) = get(&app, &token, &format!("{MARKS}?limit=1")).await;
    assert_eq!(
        (&first["marks"][0]["id"], &first["more"]),
        (&json!(id(2)), &json!(true))
    );
    let (rest, cursor) = since(&app, &token, first["cursor"].as_str()).await;
    assert_eq!(ids(&rest), [id(3)]);
    assert_eq!(since(&app, &token, Some(&cursor)).await.0, [] as [Value; 0]);
}

#[tokio::test]
async fn a_cursor_from_before_a_backup_was_restored_is_told_apart() {
    let (app, token, pool, ..) = book().await;
    one(&app, &token, bookmark(1, 1_000)).await;
    let (_, cursor) = since(&app, &token, None).await;
    let unknown = async |cursor: &str| {
        let (status, body) = get(&app, &token, &format!("{MARKS}?since={cursor}")).await;
        assert_eq!(status, StatusCode::GONE, "{cursor}");
        assert_eq!(body["reason"], "cursor_unknown", "{cursor}");
    };
    // Past the last change there is.
    let mut parts: Vec<&str> = cursor.split('.').collect();
    parts[1] = "40";
    unknown(&parts.join(".")).await;
    // As restoring leaves it: the order begins again, so a cursor isn't taken for one of this
    // order's once as many changes have come since.
    sqlx::query("UPDATE book_mark_orders SET began_at = began_at + 1")
        .execute(&pool)
        .await
        .unwrap();
    sent(&app, &token, vec![bookmark(2, 1_000), bookmark(3, 1_000)]).await;
    unknown(&cursor).await;
    let (marks, cursor) = since(&app, &token, None).await;
    assert_eq!(marks.len(), 3);
    assert_eq!(since(&app, &token, Some(&cursor)).await.0, [] as [Value; 0]);
}

#[tokio::test]
async fn a_mark_can_be_deleted_while_its_book_is_out_of_sight() {
    let (app, token, pool, ..) = book().await;
    one(&app, &token, highlight(1, 1_000)).await;
    restrict(&pool, Some(18)).await;
    since(&app, &token, None).await;
    let gone = one(&app, &token, deletion(1, 2_000)).await;
    assert_eq!(
        (&gone["status"], &gone["mark"]["deleted"]),
        (&json!("saved"), &json!(true))
    );
    // One the server never had is as any other mark there.
    assert_eq!(
        one(&app, &token, deletion(2, 2_000)).await["status"],
        "not_found"
    );
    restrict(&pool, None).await;
    let (marks, _) = since(&app, &token, None).await;
    assert_eq!((marks.len(), &marks[0]["deleted"]), (1, &json!(true)));
}

#[tokio::test]
async fn marks_in_a_book_out_of_sight_wait_until_its_back() {
    let (app, token, pool, ..) = book().await;
    sent(&app, &token, vec![highlight(1, 1_000), bookmark(2, 1_000)]).await;
    one(&app, &token, deletion(2, 2_000)).await;
    // The book has no age rating, so it's hidden from someone held to one.
    restrict(&pool, Some(18)).await;
    let refused = one(&app, &token, highlight(1, 5_000)).await;
    assert_eq!(
        refused,
        json!({"id": id(1), "status": "not_found", "mark": null, "error": "no such book or comic"})
    );
    let nowhere = with(bookmark(3, 1_000), "edition", json!("77"));
    assert_eq!(one(&app, &token, nowhere).await["error"], refused["error"]);
    // Its words aren't given; a deletion still is, and says nothing of the book.
    let (marks, cursor) = since(&app, &token, None).await;
    assert_eq!(ids(&marks), [id(2)]);
    assert_eq!(marks[0]["deleted"], true);
    // Back in sight, its marks are changes again: the device's cursor had gone past them.
    restrict(&pool, None).await;
    let (marks, cursor) = since(&app, &token, Some(&cursor)).await;
    assert_eq!(ids(&marks), [id(1)]);
    assert_eq!(marks[0]["note"], "How it starts");
    assert_eq!(since(&app, &token, Some(&cursor)).await.0, [] as [Value; 0]);
    // The same for a book that's missing for a while, or can't be read.
    for (away, back) in [
        ("missing_since = 5", "missing_since = NULL"),
        ("read_error = 'bad'", "read_error = NULL"),
        ("drm = 1", "drm = 0"),
    ] {
        let set = async |what: &str| {
            let sql = format!("UPDATE book_editions SET {what} WHERE id = 1");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .unwrap();
        };
        set(away).await;
        assert_eq!(ids(&since(&app, &token, None).await.0), [id(2)], "{away}");
        assert_eq!(
            one(&app, &token, highlight(1, 1_000)).await["status"],
            "not_found"
        );
        set(back).await;
        assert_eq!(
            ids(&since(&app, &token, Some(&cursor)).await.0),
            [id(1)],
            "{back}"
        );
    }
}

#[tokio::test]
async fn only_so_many_deletions_are_kept() {
    let (app, token, pool, ..) = book().await;
    fill(&pool, 1, 1, MOST_DELETED, Some(crate::db::now_ms())).await;
    one(&app, &token, bookmark(1, 1_000)).await;
    let deleted = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM book_marks WHERE deleted_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(deleted().await, MOST_DELETED);
    // One more, and the oldest is forgotten: a device that hadn't got to it starts over.
    one(&app, &token, deletion(1, 2_000)).await;
    assert_eq!(deleted().await, MOST_DELETED);
    let ask = async |cursor: &str| get(&app, &token, &format!("{MARKS}?since={cursor}")).await;
    assert_eq!(ask("7.0.0").await.0, StatusCode::OK, "given nothing yet");
    // The oldest was the first change; one more puts the second past what's kept.
    one(&app, &token, deletion(2, 2_000)).await;
    assert_eq!(ask("7.1.0").await.1["reason"], "cursor_too_old");
    assert_eq!(ask("7.2.0").await.0, StatusCode::OK);
}
