//! Bookmarks and highlights: kept once each, the newest change to one winning, and everything
//! that changed since a cursor told to the person's other devices, and to nobody else.

use super::super::pages::{KEPT_DELETED_MS, MOST_DELETED, MOST_IN_EDITION, MOST_MARKS};
use super::progress::send;
use super::text::book;
use super::*;

mod limits;
mod since;

const MARKS: &str = "/api/v1/books/marks";

/// A mark's id: a UUID ending in `n`.
fn id(n: usize) -> String {
    format!("3f2504e0-4f89-41d3-9a0c-{n:012x}")
}

/// A highlight of "beginning is" in the first chapter's second block, "A beginning is a …".
fn highlight(n: usize, updated: i64) -> Value {
    json!({
        "id": id(n), "edition": "1", "updated": updated, "kind": "highlight",
        "href": "chapters/c000.json", "start": {"block": 1, "offset": 2},
        "end": {"block": 1, "offset": 14}, "text": "beginning is", "before": "A ",
        "after": " a very delicate", "colour": "yellow", "note": "How it starts"
    })
}

fn bookmark(n: usize, updated: i64) -> Value {
    json!({
        "id": id(n), "edition": "1", "updated": updated, "kind": "bookmark",
        "href": "chapters/c001.json", "start": {"block": 0, "offset": 0}
    })
}

fn page_bookmark(n: usize, edition: &str, href: &str) -> Value {
    json!({"id": id(n), "edition": edition, "updated": 1_000, "kind": "bookmark", "href": href})
}

fn deletion(n: usize, updated: i64) -> Value {
    json!({"id": id(n), "edition": "1", "updated": updated, "deleted": true})
}

/// `mark` with `field` set to `value`.
fn with(mut mark: Value, field: &str, value: Value) -> Value {
    mark[field] = value;
    mark
}

/// Sends `marks`; what became of each.
async fn sent(app: &axum::Router, token: &str, marks: Vec<Value>) -> Vec<Value> {
    let (status, body) = send(app, token, "POST", MARKS, json!({"marks": marks})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["results"].as_array().unwrap().clone()
}

/// Sends one mark; what became of it.
async fn one(app: &axum::Router, token: &str, mark: Value) -> Value {
    sent(app, token, vec![mark]).await.remove(0)
}

/// What changed since `cursor`, in one answer: the marks and the next cursor.
async fn since(app: &axum::Router, token: &str, cursor: Option<&str>) -> (Vec<Value>, String) {
    let uri = cursor.map_or(MARKS.to_owned(), |c| format!("{MARKS}?since={c}"));
    let (status, body) = get(app, token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["more"], false);
    (
        body["marks"].as_array().unwrap().clone(),
        body["cursor"].as_str().unwrap().to_owned(),
    )
}

fn ids(marks: &[Value]) -> Vec<String> {
    marks
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn token_of(pool: &sqlx::SqlitePool, name: &str) -> String {
    let user = crate::auth::testing::user(pool, name, false).await;
    crate::auth::issue_token(pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

async fn restrict(pool: &sqlx::SqlitePool, max_age: Option<i64>) {
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(pool)
        .await
        .unwrap();
    let restriction = Restriction {
        libraries: None,
        max_age,
    };
    set_restriction(pool, reader, Some(&restriction))
        .await
        .unwrap();
}

/// `count` marks in edition 1 straight into the table, the first numbered `from`: live ones, or
/// ones deleted at `deleted`.
async fn fill(pool: &sqlx::SqlitePool, edition: i64, from: i64, count: i64, deleted: Option<i64>) {
    sqlx::query(
        "WITH RECURSIVE n (i) AS (SELECT ?2 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < ?2 + ?3)
         INSERT INTO book_marks (user_id, id, edition_id, kind, href, start_block, start_offset,
             updated_at, deleted_at, seq)
         SELECT u.id, printf('00000000-0000-0000-0000-%012x', i), ?1,
             iif(?4 IS NULL, 'bookmark', NULL), iif(?4 IS NULL, 'chapters/c000.json', NULL),
             iif(?4 IS NULL, 0, NULL), iif(?4 IS NULL, 0, NULL), 1, ?4, i
         FROM n, users u WHERE u.username = 'reader'",
    )
    .bind(edition)
    .bind(from)
    .bind(count)
    .bind(deleted)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO book_mark_orders (user_id, began_at, last)
         SELECT id, 7, ?1 FROM users WHERE username = 'reader'
         ON CONFLICT (user_id) DO UPDATE SET last = excluded.last",
    )
    .bind(from + count - 1)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn marks_are_kept_and_told_as_they_were_sent() {
    let (app, token, ..) = book().await;
    let results = sent(&app, &token, vec![highlight(1, 1_000), bookmark(2, 2_000)]).await;
    let mut first = highlight(1, 1_000);
    first["deleted"] = json!(false);
    assert_eq!(
        results[0],
        json!({"id": id(1), "status": "saved", "mark": first, "error": null})
    );
    let second = json!({
        "id": id(2), "edition": "1", "updated": 2_000, "deleted": false, "kind": "bookmark",
        "href": "chapters/c001.json", "start": {"block": 0, "offset": 0}, "end": null,
        "text": null, "before": null, "after": null, "colour": null, "note": null
    });
    assert_eq!(results[1]["mark"], second);
    let (marks, cursor) = since(&app, &token, None).await;
    assert_eq!(marks, [first, second]);
    assert_eq!(since(&app, &token, Some(&cursor)).await, (vec![], cursor));
}

#[tokio::test]
async fn a_mark_sent_twice_is_one_mark_and_no_change() {
    let (app, token, ..) = book().await;
    let first = one(&app, &token, highlight(1, 1_000)).await;
    let (_, cursor) = since(&app, &token, None).await;
    // The same id in capitals, as Swift writes one, is the same mark.
    let capitals = with(highlight(1, 1_000), "id", json!(id(1).to_uppercase()));
    for again in [highlight(1, 1_000), capitals] {
        assert_eq!(one(&app, &token, again).await, first);
    }
    assert_eq!(since(&app, &token, Some(&cursor)).await.0, [] as [Value; 0]);
    // Twice in one batch, and a deletion sent twice.
    let twice = sent(&app, &token, vec![bookmark(2, 5), bookmark(2, 5)]).await;
    assert_eq!(twice[0], twice[1]);
    let gone = one(&app, &token, deletion(2, 6)).await;
    let (marks, cursor) = since(&app, &token, None).await;
    assert_eq!(ids(&marks), [id(1), id(2)]);
    assert_eq!(one(&app, &token, deletion(2, 6)).await, gone);
    assert_eq!(since(&app, &token, Some(&cursor)).await.0, [] as [Value; 0]);
}

#[tokio::test]
async fn the_newest_change_wins_whatever_order_they_come_in() {
    let (app, token, ..) = book().await;
    let note = |updated, note: &str| with(highlight(1, updated), "note", json!(note));
    one(&app, &token, note(2_000, "second")).await;
    // Made before, sent after: the device is told what's kept.
    let older = one(&app, &token, note(1_000, "first")).await;
    assert_eq!(older["status"], "older");
    assert_eq!(older["mark"]["note"], "second");
    // In the same millisecond, the first to come stays.
    let tied = one(&app, &token, note(2_000, "another")).await;
    assert_eq!(
        (&tied["status"], &tied["mark"]["note"]),
        (&json!("older"), &json!("second"))
    );
    let newer = one(&app, &token, note(3_000, "third")).await;
    assert_eq!(
        (&newer["status"], &newer["mark"]["note"]),
        (&json!("saved"), &json!("third"))
    );
    let (marks, _) = since(&app, &token, None).await;
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["note"], "third");
}

#[tokio::test]
async fn a_deletion_beats_an_edit_made_before_it_and_not_one_made_after() {
    let (app, token, pool, ..) = book().await;
    one(&app, &token, highlight(1, 1_000)).await;
    let gone = one(&app, &token, deletion(1, 3_000)).await;
    assert_eq!(
        gone["mark"],
        json!({
            "id": id(1), "edition": "1", "updated": 3_000, "deleted": true, "kind": null,
            "href": null, "start": null, "end": null, "text": null, "before": null,
            "after": null, "colour": null, "note": null
        })
    );
    // None of its words are kept.
    let words: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM book_marks WHERE coalesce(text, text_before, text_after, note) IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(words, 0);
    let late = one(&app, &token, highlight(1, 2_000)).await;
    assert_eq!(
        (&late["status"], &late["mark"]["deleted"]),
        (&json!("older"), &json!(true))
    );
    // Made after the deletion, by a device that hadn't heard of it: it's back.
    let back = one(&app, &token, highlight(1, 4_000)).await;
    assert_eq!(
        (&back["status"], &back["mark"]["deleted"]),
        (&json!("saved"), &json!(false))
    );
    // At the very same time, the deletion wins, whichever comes first.
    assert_eq!(
        one(&app, &token, deletion(1, 4_000)).await["status"],
        "saved"
    );
    assert_eq!(
        one(&app, &token, highlight(1, 4_000)).await["status"],
        "older"
    );
    // A deletion that comes before the mark it deletes counts too.
    one(&app, &token, deletion(2, 2_000)).await;
    assert_eq!(
        one(&app, &token, bookmark(2, 1_000)).await["status"],
        "older"
    );
}

#[tokio::test]
async fn a_clock_ahead_is_taken_as_now_and_sending_again_changes_nothing() {
    let (app, token, ..) = book().await;
    let far = crate::db::now_ms() + 86_400_000;
    let first = one(&app, &token, highlight(1, far)).await;
    let kept = first["mark"]["updated"].as_i64().unwrap();
    assert!(kept <= crate::db::now_ms(), "{kept}");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert_eq!(one(&app, &token, highlight(1, far)).await, first);
    // Sent again after another device's change, it's still the change made before that one.
    let changed = with(highlight(1, crate::db::now_ms()), "note", json!("changed"));
    assert_eq!(one(&app, &token, changed).await["status"], "saved");
    let again = one(&app, &token, highlight(1, far)).await;
    assert_eq!(
        (&again["status"], &again["mark"]["note"]),
        (&json!("older"), &json!("changed"))
    );
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    one(&app, &token, deletion(1, crate::db::now_ms())).await;
    let again = one(&app, &token, highlight(1, far)).await;
    assert_eq!(
        (&again["status"], &again["mark"]["deleted"]),
        (&json!("older"), &json!(true))
    );
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // A change made after it by a device whose clock is right still wins.
    let next = with(highlight(1, crate::db::now_ms()), "note", json!("later"));
    assert_eq!(one(&app, &token, next).await["status"], "saved");
}

#[tokio::test]
async fn marks_are_their_persons_alone() {
    let (app, token, pool, ..) = book().await;
    one(&app, &token, highlight(1, 1_000)).await;
    let other = token_of(&pool, "other").await;
    assert_eq!(since(&app, &other, None).await.0, [] as [Value; 0]);
    // The same id sent by someone else is a mark of theirs: nothing says it's taken, and the
    // first person's stays as it was.
    let theirs = with(highlight(1, 9_000), "note", json!("mine"));
    assert_eq!(one(&app, &other, theirs).await["status"], "saved");
    one(&app, &other, deletion(1, 10_000)).await;
    let (marks, _) = since(&app, &token, None).await;
    assert_eq!(marks[0]["note"], "How it starts");
    // Nobody signed in, nobody's marks.
    assert_eq!(get(&app, "wrong", MARKS).await.0, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&app, "wrong", "POST", MARKS, json!({"marks": []})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn comics_have_bookmarks_on_their_pages_only() {
    let (app, token, ..) = comics().await;
    let on = |href: &str| page_bookmark(1, "1", href);
    let start = json!({"block": 0, "offset": 0});
    for bad in [
        on("p002.jpg"),
        on("chapters/c000.json"),
        with(on("p000.jpg"), "start", start),
        with(on("p000.jpg"), "text", json!("words")),
        with(highlight(1, 1_000), "href", json!("p000.jpg")),
    ] {
        assert_eq!(
            one(&app, &token, bad.clone()).await["status"],
            "invalid",
            "{bad}"
        );
    }
    let kept = one(&app, &token, on("p001.jpg")).await;
    assert_eq!(
        (
            &kept["status"],
            &kept["mark"]["href"],
            &kept["mark"]["start"]
        ),
        (&json!("saved"), &json!("p001.jpg"), &Value::Null)
    );
}

#[tokio::test]
async fn a_mark_stays_in_its_book_and_can_change_after_its_chapter_goes() {
    let (app, token, pool, ..) = book().await;
    one(&app, &token, highlight(1, 1_000)).await;
    sqlx::raw_sql(
        "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             SELECT 2, library_id, 'b.epub', format, 1, 1, 1, 1, 1, work_id, 'B'
             FROM book_editions WHERE id = 1;
         INSERT INTO book_chapters (edition_id, number, title, parts, words, images)
             SELECT 2, number, title, parts, words, images FROM book_chapters WHERE edition_id = 1;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let moved = with(highlight(1, 2_000), "edition", json!("2"));
    assert_eq!(one(&app, &token, moved).await["status"], "invalid");
    let elsewhere = with(deletion(1, 2_000), "edition", json!("2"));
    assert_eq!(one(&app, &token, elsewhere).await["status"], "invalid");
    // The book's file was replaced by one without the chapter.
    sqlx::query("DELETE FROM book_chapters WHERE edition_id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let noted = with(highlight(1, 2_000), "note", json!("still here"));
    assert_eq!(one(&app, &token, noted).await["status"], "saved");
    assert_eq!(
        one(&app, &token, highlight(2, 2_000)).await["status"],
        "invalid"
    );
}

#[tokio::test]
async fn marks_go_with_their_person_and_their_edition() {
    let (app, token, pool, ..) = book().await;
    let other = token_of(&pool, "other").await;
    one(&app, &token, highlight(1, 1_000)).await;
    one(&app, &other, highlight(1, 1_000)).await;
    let left = async || -> (i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM book_marks), (SELECT count(*) FROM book_mark_orders)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(left().await, (2, 2));
    sqlx::query("DELETE FROM users WHERE username = 'other'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(left().await, (1, 1));
    sqlx::query("DELETE FROM book_editions WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(left().await, (0, 1));
}
