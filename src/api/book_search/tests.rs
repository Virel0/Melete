use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

async fn get(app: &Router, uri: &str, token: &str) -> (StatusCode, Value) {
    let request = Request::get(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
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

async fn turn_on(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_OPEN_LIBRARY', 'on', 0)",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn nothing_is_asked_while_open_library_is_off() {
    let pool = crate::db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, alice.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1;
    let (client, log) = open_library::testing::start().await;
    let app = routes(pool.clone(), Some(Arc::new(client)));
    let (status, body) = get(
        &app,
        "/api/v1/requests/search/books?kind=book&q=Dune",
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("Open Library is off")
    );
    assert!(log.lock().unwrap().is_empty(), "nothing left the server");
    turn_on(&pool).await;
    let without = routes(pool.clone(), None);
    let uri = "/api/v1/requests/search/books?kind=book&q=Dune";
    assert_eq!(get(&without, uri, &token).await.0, StatusCode::CONFLICT);
    for bad in [
        "kind=comic&q=Dune",
        "kind=book&q=%20",
        "kind=book&q=Dune&author=",
    ] {
        let uri = format!("/api/v1/requests/search/books?{bad}");
        assert_eq!(
            get(&app, &uri, &token).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn works_found_are_kept_and_marked_in_the_library_wanted_or_asked_for() {
    let pool = crate::db::open_in_memory().await;
    turn_on(&pool).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, alice.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1;
    let (client, log) = open_library::testing::start().await;
    let app = routes(pool.clone(), Some(Arc::new(client)));
    let uri = "/api/v1/requests/search/books?kind=book&q=Dune&author=Frank%20Herbert";
    let (status, found) = get(&app, uri, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        found,
        json!([{
            "kind": "book", "title": "Dune", "author": "Frank Herbert", "year": 1965,
            "ol_work_id": "OL893415W", "in_library": false, "wanted": false, "requested": false,
        }])
    );
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let documented: Vec<&String> = spec["components"]["schemas"]["BookCandidate"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    let mut given: Vec<&String> = found[0].as_object().unwrap().keys().collect();
    given.sort();
    let mut documented = documented;
    documented.sort();
    assert_eq!(given, documented);
    assert_eq!(log.lock().unwrap()[0]["author"], "Frank Herbert");
    let kept = open_library::kept(&pool, "OL893415W")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.isbns, ["9780441172719"]);

    // An edition with one of its ISBNs is the work, whatever its file calls it; a request for
    // it marks it asked for, and the wanted list as wanted (for books, not audiobooks).
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'books', 'books', '/b');
         INSERT INTO book_works (id, key, title) VALUES (1, 'name:someone␟dune deluxe', 'x');
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, isbn)
             VALUES (1, 'x.epub', 'epub', 1, 0, 1, 1, 1, 1, 'x', '9780441172719');
         INSERT INTO wanted_books (kind, title, author, key, monitored, added_at, ol_work_id)
             VALUES ('book', 'Dune', 'Frank Herbert', 'other', 1, 0, 'OL893415W');",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO requests (user_id, kind, title, author, ol_work_id, state, created_at)
         VALUES (?, 'book', 'Dune', 'Frank Herbert', 'OL893415W', 'requested', 0)",
    )
    .bind(alice.id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, found) = get(&app, uri, &token).await;
    let marks = |c: &Value| {
        (
            c["in_library"].clone(),
            c["wanted"].clone(),
            c["requested"].clone(),
        )
    };
    assert_eq!(marks(&found[0]), (json!(true), json!(true), json!(true)));
    let audio = "/api/v1/requests/search/books?kind=audiobook&q=Dune";
    let (_, found) = get(&app, audio, &token).await;
    assert_eq!(marks(&found[0]), (json!(false), json!(false), json!(false)));
}
