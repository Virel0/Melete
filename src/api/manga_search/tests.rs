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

#[tokio::test]
async fn series_found_are_kept_and_say_how_much_of_them_is_here() {
    let pool = crate::db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, alice.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1;
    let (client, log) = mangaupdates::testing::start().await;
    let app = routes(pool.clone(), Some(Arc::new(client)));
    let uri = "/api/v1/requests/search/manga?q=Berserk";

    // Off: refused, and nothing leaves the server.
    let (status, body) = get(&app, uri, &token).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("MangaUpdates is off")
    );
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_MANGAUPDATES', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let bad = "/api/v1/requests/search/manga?q=%20";
    assert_eq!(get(&app, bad, &token).await.0, StatusCode::BAD_REQUEST);
    assert!(log.lock().unwrap().is_empty());

    // Two volumes (one in two files) in a comics library she may see, one only in a library
    // hidden from her, and another series whose name starts the same.
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES
             (3, 'comics', 'comics', '/c'), (4, 'hidden', 'comics', '/h');
         INSERT INTO book_works (id, key, title) VALUES
             (1, 'series:berserk' || char(31) || '1', 'x'),
             (2, 'series:berserk' || char(31) || '2', 'x'),
             (3, 'series:berserk' || char(31) || '3', 'x'),
             (4, 'series:berserk 2' || char(31) || '1', 'x');
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (3, '1.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'x'), (3, '1b.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'x'),
             (3, '2.cbz', 'cbz', 1, 0, 1, 1, 1, 2, 'x'), (4, '3.cbz', 'cbz', 1, 0, 1, 1, 1, 3, 'x'),
             (3, 'other.cbz', 'cbz', 1, 0, 1, 1, 1, 4, 'x');",
    )
    .execute(&pool)
    .await
    .unwrap();
    for sql in [
        "INSERT INTO user_access (user_id, all_libraries, updated_at) VALUES (?, 0, 0)",
        "INSERT INTO user_libraries (user_id, library_id) VALUES (?, 3)",
    ] {
        sqlx::query(sql)
            .bind(alice.id)
            .execute(&pool)
            .await
            .unwrap();
    }
    let (status, found) = get(&app, uri, &token).await;
    assert_eq!(status, StatusCode::OK);
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let mut documented: Vec<&String> =
        spec["components"]["schemas"]["MangaCandidate"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
    documented.sort();
    let mut given: Vec<&String> = found[0].as_object().unwrap().keys().collect();
    given.sort();
    assert_eq!(given, documented);
    assert_eq!(
        found,
        json!([{
            "title": "Berserk", "kind": "Manga", "year": 1989, "mu_series_id": 1,
            "volumes_in_library": 2, "wanted": false, "requested": false,
        }])
    );
    assert_eq!(
        crate::mangaupdates::kept(&pool, 1)
            .await
            .unwrap()
            .unwrap()
            .title,
        "Berserk"
    );
}
