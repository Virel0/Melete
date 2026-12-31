use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

const TITLES: &str = "/api/v1/manage/books/titles";

/// A manga with volume 1 of the three it has out, a book, a book only wanted, an audiobook on
/// its way, a comic nobody asked for, and a wanted one not looked for.
async fn shelves() -> (SqlitePool, Router, String) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'books', 'books', '/b', NULL), (2, 'audiobooks', 'audiobooks', '/a', NULL),
             (3, 'manga', 'comics', '/m', 'manga'), (4, 'comics', 'comics', '/c', NULL);
         INSERT INTO book_series (id, key, name) VALUES (1, 'harbourlights', 'Harbour Lights');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'a', 'Harbour Lights 1', 1, '1', 1), (3, 'c', 'One Shot', NULL, NULL, NULL),
             (4, 'name:renn␟salt', 'The Salt Road', NULL, NULL, NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, cover,
             read_error, drm) VALUES
             (1, 3, 'H/1.cbz', 'cbz', 20, 1, 1, 9, 1, 1, 'x', '1.jpg', NULL, 0),
             (3, 4, 'one.cbr', 'cbr', 5, 1, 4, 9, 1, 3, 'x', NULL, 'CBR is not read', 0),
             (4, 1, 'salt.epub', 'epub', 3, 1, 2, 9, 1, 4, 'x', 'c.jpg', NULL, 0);
         INSERT INTO book_people (id, key, name) VALUES (1, 'o', 'Odile Renn');
         INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
             (4, 1, 'author', 0);
         INSERT INTO wanted_books (id, kind, title, author, key, library_id, monitored, added_at)
             VALUES (1, 'book', 'The Salt Road', 'Odile Renn', 'name:renn␟salt', 1, 1, 5),
             (2, 'book', 'Far Quay', 'Bram Lund', 'name:lund␟far', 1, 1, 6),
             (3, 'audiobook', 'The Salt Road', 'Odile Renn', 'name:renn␟salt', 2, 1, 7),
             (4, 'book', 'Set Aside', 'Bram Lund', 'name:lund␟set', NULL, 0, 8);
         INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at,
             volumes_seen) VALUES (1, 'Harbour Lights', 'harbourlights', 1, 1, 'all', 1, 9, 3);
         INSERT INTO downloads (id, source, title, decision, state, progress, added_at, updated_at,
             wanted_book_id, infohash) VALUES
             (1, 'torrent', 'Renn - The Salt Road M4B', '{}', 'downloading', 40, 1, 1, 3,
              '0123456789abcdef0123456789abcdef01234567');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let admin = auth::testing::user(&pool, "admin", true).await;
    let token = auth::issue_token(&pool, admin.id, TokenKind::Session, "t").await;
    (pool.clone(), routes(pool), token.unwrap().1)
}

async fn send(
    app: &Router,
    token: &str,
    (method, path): (&str, &str),
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get_json(app: &Router, token: &str, path: &str) -> Value {
    let (status, body) = send(app, token, ("GET", path), None).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

fn ids(body: &Value) -> Vec<&str> {
    let items = body["items"].as_array().unwrap();
    items.iter().map(|t| t["id"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn held_and_wanted_titles_are_one_list_with_where_each_stands() {
    let (_pool, app, token) = shelves().await;
    let body = get_json(&app, &token, TITLES).await;
    let stands: Vec<_> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["id"].as_str().unwrap(),
                t["kind"].as_str().unwrap(),
                t["state"].as_str().unwrap(),
                t["monitored"].as_bool(),
            )
        })
        .collect();
    assert_eq!(
        stands,
        [
            ("wb2", "book", "missing", Some(true)),
            ("s1", "manga", "missing", Some(true)),
            ("c3", "comic", "in_library", None),
            ("wb4", "book", "unmonitored", Some(false)),
            ("b4", "book", "in_library", Some(true)),
            ("wb3", "audiobook", "downloading", Some(true)),
        ]
    );
    assert_eq!(
        body["counts"],
        json!({"all": 6, "in_library": 2, "downloading": 1, "missing": 2, "unmonitored": 1,
               "wanted": 5, "problems": 1})
    );
    let manga = &body["items"][1];
    assert_eq!(
        (manga["volumes"].as_i64(), manga["missing"].as_i64()),
        (Some(1), Some(2))
    );
    assert_eq!(manga["cover"], 1);
    assert_eq!(body["items"][4]["author"], "Odile Renn");
    assert_eq!(body["items"][0]["libraries"], json!(["books"]));
}

#[tokio::test]
async fn titles_are_narrowed_sorted_and_paged() {
    let (_pool, app, token) = shelves().await;
    for (query, expected) in [
        ("show=missing", vec!["wb2", "s1"]),
        ("show=unmonitored", vec!["wb4"]),
        ("show=problems", vec!["c3"]),
        ("kind=audiobooks", vec!["wb3"]),
        ("kind=comics&sort=newest", vec!["c3", "s1"]),
        ("library=manga", vec!["s1"]),
        ("q=LUND", vec!["wb2", "wb4"]),
        ("sort=author&limit=3", vec!["wb2", "wb4", "b4"]),
        ("sort=size&limit=1", vec!["s1"]),
        ("limit=2&offset=4", vec!["b4", "wb3"]),
        ("q=%25", vec![]),
    ] {
        let body = get_json(&app, &token, &format!("{TITLES}?{query}")).await;
        assert_eq!(ids(&body), expected, "{query}");
    }
    let books = get_json(&app, &token, &format!("{TITLES}?kind=books&show=missing")).await;
    assert_eq!(
        (&books["total"], &books["counts"]["all"]),
        (&json!(1), &json!(3))
    );
    for query in ["show=films", "sort=colour", "shown=missing"] {
        let path = format!("{TITLES}?{query}");
        let (status, _) = send(&app, &token, ("GET", &path), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn one_title_has_its_files_and_what_it_lacks() {
    let (_pool, app, token) = shelves().await;
    let manga = get_json(&app, &token, &format!("{TITLES}/s1")).await;
    assert_eq!(manga["missing_volumes"], json!(["2", "3"]));
    assert_eq!(manga["files"][0]["path"], "H/1.cbz");
    assert_eq!(manga["progress"]["step"], "searching");
    // By the name it had before any of it was here.
    let same = get_json(&app, &token, &format!("{TITLES}/wc1")).await;
    assert_eq!(same["title"]["id"], "s1");
    let held = get_json(&app, &token, &format!("{TITLES}/c3")).await;
    assert_eq!(held["progress"], json!(null));
    assert_eq!(held["files"][0]["problem"], "CBR is not read");
    for gone in ["s9", "wb9", "é", "x"] {
        let path = format!("{TITLES}/{}", gone.replace('é', "%C3%A9"));
        let (status, _) = send(&app, &token, ("GET", &path), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
    }
}

#[tokio::test]
async fn several_are_changed_at_once_and_nothing_here_is_touched() {
    let (pool, app, token) = shelves().await;
    let change = ("POST", "/api/v1/manage/books/selection");
    for (action, changed) in [
        ("unmonitor", 2),
        ("unmonitor", 0),
        ("monitor", 2),
        ("remove", 2),
    ] {
        let body = json!({"action": action, "books": [1, 77], "comics": [1]});
        let (status, answer) = send(&app, &token, change, Some(body)).await;
        assert_eq!(
            (status, answer),
            (StatusCode::OK, json!({"changed": changed})),
            "{action}"
        );
    }
    let body = get_json(&app, &token, TITLES).await;
    assert_eq!(body["counts"]["wanted"], 3);
    let editions: i64 = sqlx::query_scalar("SELECT count(*) FROM book_editions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(editions, 3);
    for wrong in [
        json!({"action": "remove", "books": [], "comics": []}),
        json!({"action": "delete", "books": [1], "comics": []}),
    ] {
        let (status, _) = send(&app, &token, change, Some(wrong)).await;
        assert!(status.is_client_error());
    }
    let user = auth::testing::user(&pool, "alice", false).await;
    let theirs = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
    let body = json!({"action": "remove", "books": [2], "comics": []});
    let (status, _) = send(&app, &theirs.unwrap().1, change, Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
