use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// Two volumes of a manga (one unreadable), a comic with no series, a book as an EPUB and a
/// MOBI, its audiobook, a copy-protected book, and one no longer there.
async fn shelves() -> (SqlitePool, Router, String) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'books', 'books', '/b', NULL), (2, 'audiobooks', 'audiobooks', '/a', NULL),
             (3, 'manga', 'comics', '/m', 'manga'), (4, 'comics', 'comics', '/c', NULL);
         INSERT INTO book_series (id, key, name) VALUES (1, 's', 'Harbour Lights'),
             (2, 't', 'The Salt Cycle');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'a', 'Harbour Lights 1', 1, '1', 1), (2, 'b', 'Harbour Lights 2', 1, '2', 2),
             (3, 'c', 'One Shot', NULL, NULL, NULL), (4, 'd', 'The Salt Road', 2, '1', 1),
             (5, 'e', 'Locked', NULL, NULL, NULL), (6, 'f', 'Gone', NULL, NULL, NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, cover,
             read_error, drm, missing_since) VALUES
             (1, 3, 'H/2.cbz', 'cbz', 20, 1, 1, 9, 1, 2, 'x', '1.jpg', NULL, 0, NULL),
             (2, 3, 'H/1.cbr', 'cbr', 10, 1, 1, 9, 1, 1, 'x', NULL, 'CBR is not read', 0, NULL),
             (3, 4, 'one.cbz', 'cbz', 5, 1, 4, 9, 1, 3, 'x', '1.jpg', NULL, 0, NULL),
             (4, 1, 'salt.epub', 'epub', 3, 1, 2, 9, 1, 4, 'x', 'c.jpg', NULL, 0, NULL),
             (5, 1, 'salt.mobi', 'mobi', 4, 1, 2, 9, 1, 4, 'x', NULL, 'MOBI is not read', 0, NULL),
             (6, 2, 'salt.m4b', 'm4b', 900, 1, 3, 9, 1, 4, 'x', NULL, NULL, 0, NULL),
             (7, 1, 'locked.epub', 'epub', 2, 1, 1, 9, 1, 5, 'x', 'c.jpg', NULL, 1, NULL),
             (8, 1, 'gone.epub', 'epub', 2, 1, 1, 5, 1, 6, 'x', NULL, NULL, 0, 7);
         INSERT INTO book_people (id, key, name) VALUES (1, 'o', 'Odile Renn');
         INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
             (4, 1, 'author', 0), (6, 1, 'author', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let admin = auth::testing::user(&pool, "admin", true).await;
    let token = auth::issue_token(&pool, admin.id, TokenKind::Session, "t").await;
    (pool.clone(), routes(pool), token.unwrap().1)
}

async fn ask(app: &Router, token: &str, query: &str) -> (StatusCode, Value) {
    let request = Request::get(format!("/api/v1/manage/books{query}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn titles(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            format!(
                "{} {}",
                i["kind"].as_str().unwrap(),
                i["title"].as_str().unwrap()
            )
        })
        .collect()
}

#[tokio::test]
async fn everything_held_is_listed_with_its_files_and_whats_wrong() {
    let (_pool, app, token) = shelves().await;
    let (status, body) = ask(&app, &token, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        titles(&body),
        [
            "manga Harbour Lights",
            "book Locked",
            "comic One Shot",
            "audiobook The Salt Road",
            "book The Salt Road"
        ]
    );
    assert_eq!(body["total"], 5);
    assert_eq!(
        body["counts"],
        json!({"all": 5, "books": 2, "comics": 2, "audiobooks": 1, "problems": 3})
    );
    // A series' volumes in order, the readable one's cover standing for it.
    assert_eq!(
        body["items"][0],
        json!({
            "kind": "manga", "title": "Harbour Lights", "author": null, "size": 30,
            "problems": 1, "cover": 1,
            "files": [
                {"id": 2, "library": "manga", "path": "H/1.cbr", "format": "cbr", "size": 10,
                 "problem": "CBR is not read"},
                {"id": 1, "library": "manga", "path": "H/2.cbz", "format": "cbz", "size": 20,
                 "problem": null}
            ]
        })
    );
    // A copy-protected book says so, and has no cover to show: it's never opened.
    assert_eq!(body["items"][1]["cover"], json!(null));
    assert_eq!(
        body["items"][1]["files"][0]["problem"],
        "it's copy-protected, so it isn't opened"
    );
    // A book and its audiobook are one work and two rows.
    assert_eq!(body["items"][3]["size"], 900);
    assert_eq!(body["items"][4]["author"], "Odile Renn");
    assert_eq!(body["items"][4]["files"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn titles_are_narrowed_sorted_and_paged() {
    let (_pool, app, token) = shelves().await;
    for (query, expected) in [
        (
            "?show=problems",
            vec!["manga Harbour Lights", "book Locked", "book The Salt Road"],
        ),
        (
            "?show=comics",
            vec!["manga Harbour Lights", "comic One Shot"],
        ),
        ("?show=audiobooks", vec!["audiobook The Salt Road"]),
        (
            "?q=odile",
            vec!["audiobook The Salt Road", "book The Salt Road"],
        ),
        ("?q=%25", vec![]),
        ("?show=books&q=LOCK", vec!["book Locked"]),
        (
            "?sort=size&limit=2",
            vec!["audiobook The Salt Road", "manga Harbour Lights"],
        ),
        ("?sort=newest&limit=1", vec!["comic One Shot"]),
        (
            "?limit=2&offset=3",
            vec!["audiobook The Salt Road", "book The Salt Road"],
        ),
    ] {
        let (status, body) = ask(&app, &token, query).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(titles(&body), expected, "{query}");
        assert_eq!(body["counts"]["all"], 5, "{query}");
    }
    assert_eq!(ask(&app, &token, "?limit=1").await.1["total"], 5);
    for query in ["?show=films", "?sort=colour", "?shown=books"] {
        assert_eq!(
            ask(&app, &token, query).await.0,
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
}

#[tokio::test]
async fn only_admins_see_it() {
    let (pool, app, _) = shelves().await;
    let user = auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
    assert_eq!(
        ask(&app, &token.unwrap().1, "").await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(ask(&app, "wrong", "").await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_series_volumes_come_before_its_loose_chapters() {
    let (pool, app, token) = shelves().await;
    sqlx::raw_sql(
        "INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (7, 'g', 'Harbour Lights c1', 1, 'c1', 1);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, cover, drm)
             VALUES (9, 3, 'H/0 c1.cbz', 'cbz', 1, 1, 1, 9, 1, 7, 'x', '1.jpg', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, body) = ask(&app, &token, "?q=harbour").await;
    let title = &body["items"][0];
    let files: Vec<i64> = title["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["id"].as_i64().unwrap())
        .collect();
    assert_eq!(files, [2, 1, 9]);
    assert_eq!(title["cover"], 1);
}
