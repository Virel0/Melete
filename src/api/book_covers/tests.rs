use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

async fn get(app: &Router, uri: &str, token: &str) -> (StatusCode, Option<String>, Vec<u8>) {
    let request = Request::get(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, kind, bytes.to_vec())
}

async fn token(pool: &SqlitePool, name: &str, admin: bool) -> String {
    let user = crate::auth::testing::user(pool, name, admin).await;
    auth::issue_token(pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

/// Dune wanted by its Open Library work, which has cover 1234; Emma by a work with none; and
/// Ulysses asked for by title and author alone.
async fn wanted(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO open_library_works (id, title, author, isbns, seen_at, cover_id) VALUES
             ('OL893415W', 'Dune', 'Frank Herbert', '[]', 0, 1234),
             ('OL66554W', 'Emma', 'Jane Austen', '[]', 0, NULL);
         INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at, ol_work_id)
             VALUES (1, 'book', 'Dune', 'Frank Herbert', 'name:dune', 1, 0, 'OL893415W'),
                    (2, 'book', 'Emma', 'Jane Austen', 'name:emma', 1, 0, 'OL66554W'),
                    (3, 'book', 'Ulysses', 'James Joyce', 'name:ulysses', 1, 0, NULL);",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn an_admin_gets_a_wanted_books_cover_fetched_once_while_open_library_is_on() {
    let pool = crate::db::open_in_memory().await;
    wanted(&pool).await;
    let admin = token(&pool, "alice", true).await;
    let bob = token(&pool, "bob", false).await;
    let (client, log) = open_library::testing::start().await;
    let dir = tempfile::tempdir().unwrap();
    let app = routes(pool.clone(), Some(Arc::new(client)), dir.path().into());

    // Off: nothing is asked.
    let (status, ..) = get(&app, "/api/v1/wanted/books/1/cover", &admin).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(log.lock().unwrap().is_empty(), "nothing left the server");

    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_OPEN_LIBRARY', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (status, kind, bytes) = get(&app, "/api/v1/wanted/books/1/cover", &admin).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kind.as_deref(), Some("image/png"));
    assert_eq!(bytes, open_library::testing::COVER);
    assert_eq!(log.lock().unwrap().len(), 1, "only the cover was asked for");

    for (uri, why) in [
        ("/api/v1/wanted/books/2/cover", "its work has no cover"),
        ("/api/v1/wanted/books/3/cover", "it has no work"),
        ("/api/v1/wanted/books/9/cover", "no such wanted book"),
    ] {
        assert_eq!(
            get(&app, uri, &admin).await.0,
            StatusCode::NOT_FOUND,
            "{why}"
        );
    }
    assert_eq!(log.lock().unwrap().len(), 1);
    assert_eq!(
        get(&app, "/api/v1/wanted/books/1/cover", &bob).await.0,
        StatusCode::FORBIDDEN
    );

    // Turned off again, the kept cover is still served.
    sqlx::query("DELETE FROM settings WHERE name = 'MELETE_OPEN_LIBRARY'")
        .execute(&pool)
        .await
        .unwrap();
    let (status, _, bytes) = get(&app, "/api/v1/wanted/books/1/cover", &admin).await;
    assert_eq!(
        (status, bytes.as_slice()),
        (StatusCode::OK, open_library::testing::COVER)
    );
    assert_eq!(log.lock().unwrap().len(), 1);
}
