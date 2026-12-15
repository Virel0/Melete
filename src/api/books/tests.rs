use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::access::{Restriction, set_restriction};

/// Books in library 1, comics in library 2 (category manga) and 3. Works: a book in a series,
/// one without, a comic of a series at 1 and 10.5 rated Teen, one unrated; a copy-protected
/// book, one that couldn't be read, a MOBI, a PDF and a missing book aren't listed.
const ROWS: &str = r#"
INSERT INTO libraries (id, name, kind, path, category) VALUES (1, 'books', 'books', '/b', NULL),
    (2, 'manga', 'comics', '/m', 'manga'), (3, 'comics', 'comics', '/c', NULL);
INSERT INTO book_people (id, key, name) VALUES (1, 'frankherbert', 'Frank Herbert'),
    (2, 'someoneelse', 'Someone Else'), (3, 'mangaka', 'Mangaka');
INSERT INTO book_series (id, key, name) VALUES (1, 'dunesaga', 'Dune Saga'),
    (2, 'somemanga', 'Some Manga');
INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
    (1, 'w1', 'Dune', 1, '1', 1), (2, 'w2', 'Alone', NULL, NULL, NULL),
    (3, 'w3', 'Some Manga 1', 2, '1', 1), (4, 'w4', 'Extra', 2, '10.5', 10.5),
    (5, 'w5', 'Unrated', NULL, NULL, NULL), (6, 'w6', 'Hidden', NULL, NULL, NULL);
INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
    first_seen_generation, seen_generation, read_version, work_id, title, published, language,
    pages, age_rating, drm, read_error, missing_since) VALUES
    (1, 1, 'dune.epub', 'epub', 1, 1, 1, 1, 1, 1, 'Dune', '1965-08-01', 'en', NULL, NULL, 0, NULL, NULL),
    (2, 1, 'alone.epub', 'epub', 1, 1, 1, 1, 1, 2, 'Alone', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (3, 2, 'v01.cbz', 'cbz', 1, 1, 1, 1, 1, 3, 'Some Manga 1', '2019', 'ja', 180, 13, 0, NULL, NULL),
    (4, 2, 'c10.5', 'images', 1, 1, 1, 1, 1, 4, 'Extra', NULL, NULL, 20, 13, 0, NULL, NULL),
    (5, 3, 'unrated.cbz', 'cbz', 1, 1, 1, 1, 1, 5, 'Unrated', NULL, NULL, 30, NULL, 0, NULL, NULL),
    (6, 1, 'locked.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 1, NULL, NULL),
    (7, 1, 'broken.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, 'bad', NULL),
    (8, 1, 'kindle.mobi', 'mobi', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (9, 1, 'dune.pdf', 'pdf', 1, 1, 1, 1, 1, 1, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (10, 1, 'gone.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, 5);
INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
    (1, 1, 'author', 0), (1, 2, 'author', 1), (1, 2, 'translator', 0), (3, 3, 'author', 0);
"#;

async fn get(app: &axum::Router, token: &str, uri: &str) -> (StatusCode, Value) {
    let request = Request::get(uri)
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

async fn setup() -> (sqlx::SqlitePool, axum::Router, String) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(ROWS).execute(&pool).await.unwrap();
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    (pool.clone(), super::routes(pool), token)
}

#[tokio::test]
async fn lists_readable_editions_in_the_apps_shape() {
    let (_, app, token) = setup().await;
    let (status, body) = get(&app, &token, "/api/v1/books/library").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["2", "1", "3", "4", "5"]);
    assert_eq!(
        body[1],
        json!({
            "kind": "book", "id": "1", "series": "Dune Saga", "path": "api/v1/books/editions/1/",
            "volume": null, "year": 1965, "pages": null, "prepared": null, "title": "Dune",
            "author": "Frank Herbert", "position": 1, "words": null, "chapters": null,
            "number": "1", "authors": ["Frank Herbert", "Someone Else"], "format": "epub",
            "language": "en", "library_id": 1
        })
    );
    // A book in no series is its own.
    assert_eq!(body[0]["series"], "Alone");
    assert_eq!(body[0]["position"], Value::Null);
    assert_eq!(
        body[2],
        json!({
            "kind": "manga", "id": "3", "series": "Some Manga", "path": "api/v1/books/editions/3/",
            "volume": 1, "year": 2019, "pages": 180, "prepared": false, "title": "Some Manga 1",
            "author": "Mangaka", "position": null, "words": null, "chapters": null,
            "number": "1", "authors": ["Mangaka"], "format": "cbz", "language": "ja",
            "library_id": 2
        })
    );
    // 10.5 is no whole volume: its number says it.
    assert_eq!(
        (&body[3]["volume"], &body[3]["number"]),
        (&Value::Null, &json!("10.5"))
    );
}

#[tokio::test]
async fn a_restricted_reader_sees_only_their_libraries_and_ratings() {
    let (pool, app, token) = setup().await;
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let ids = |body: Value| -> Vec<String> {
        body.as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let restrict = |libraries: Option<Vec<i64>>, max_age: Option<i64>| {
        let pool = pool.clone();
        async move {
            set_restriction(&pool, reader, Some(&Restriction { libraries, max_age }))
                .await
                .unwrap();
        }
    };
    restrict(Some(vec![2, 3]), None).await;
    assert_eq!(
        ids(get(&app, &token, "/api/v1/books/library").await.1),
        ["3", "4", "5"]
    );
    // Rated for 13: too old at 12, and a comic without a rating is hidden too.
    restrict(None, Some(12)).await;
    assert!(ids(get(&app, &token, "/api/v1/books/library").await.1).is_empty());
    restrict(None, Some(13)).await;
    assert_eq!(
        ids(get(&app, &token, "/api/v1/books/library").await.1),
        ["3", "4"]
    );
    let (status, _) = get(&app, "wrong", "/api/v1/books/library").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
