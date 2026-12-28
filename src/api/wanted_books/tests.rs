use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

async fn send(app: &Router, method: &str, uri: &str, token: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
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
async fn admins_see_wanted_comics_with_their_volumes_and_take_them_off() {
    let pool = crate::db::open_in_memory().await;
    let admin = crate::auth::testing::user(&pool, "admin", true).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let token = |id| {
        let pool = pool.clone();
        async move {
            auth::issue_token(&pool, id, TokenKind::Session, "t")
                .await
                .unwrap()
                .1
        }
    };
    let (admin, alice) = (token(admin.id).await, token(alice.id).await);
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'comics', 'comics', '/c');
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'series:berserk␟10', 'Berserk 10', 1, '10', 10),
             (2, 'series:berserk␟2', 'Berserk 2', 1, '2', 2);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (3, 'Berserk/10.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'Berserk 10'),
             (3, 'Berserk/2.cbz', 'cbz', 1, 0, 1, 1, 1, 2, 'Berserk 2');
         INSERT INTO wanted_comics (id, title, key, manga, colour, library_id, monitored, wants,
             follow_new, added_at) VALUES (7, 'Berserk', 'berserk', 1, 'colour', 3, 1, 'listed', 0, 0);
         INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES
             (7, '11', 11), (7, '3', 3);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone());
    assert_eq!(
        send(&app, "GET", "/api/v1/wanted/comics", &alice).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, comics) = send(&app, "GET", "/api/v1/wanted/comics", &admin).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &comics[0]["volumes"],
            &comics[0]["in_library"],
            &comics[0]["colour"]
        ),
        (&json!(["3", "11"]), &json!(["2", "10"]), &json!("colour"))
    );
    assert_eq!(
        send(&app, "DELETE", "/api/v1/wanted/comics/7", &admin)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&app, "DELETE", "/api/v1/wanted/comics/7", &admin)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, "DELETE", "/api/v1/wanted/books/1", &admin)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM wanted_comic_volumes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn an_admin_wants_a_comics_chapters_from_one_on() {
    let pool = crate::db::open_in_memory().await;
    let admin = crate::auth::testing::user(&pool, "admin", true).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let issue = async |id| {
        auth::issue_token(&pool, id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1
    };
    let (admin, alice) = (issue(admin.id).await, issue(alice.id).await);
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'comics', 'comics', '/c');
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'v2', 'Berserk 2', 1, '2', 2), (2, 'c12', 'Berserk c12', 1, 'c12.5', 12.5);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (1, 3, 'Berserk/2.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'Berserk 2'),
             (2, 3, 'Berserk/c12.5.cbz', 'cbz', 1, 0, 1, 1, 1, 2, 'Berserk c12.5');
         WITH RECURSIVE n (at) AS (VALUES (0) UNION ALL SELECT at + 1 FROM n WHERE at < 9)
         INSERT INTO book_pages (edition_id, number, name, chapter)
             SELECT 1, at, 'Berserk c011 - p' || at || '.jpg', '11' FROM n;
         INSERT INTO wanted_comics (id, title, key, manga, library_id, monitored, wants,
             follow_new, added_at) VALUES (7, 'Berserk', 'berserk', 1, 3, 1, 'all', 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone());
    let uri = "/api/v1/wanted/comics/7/chapters";
    let put = async |uri: &str, token: &str, body: Value| {
        let request = Request::put(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    };
    let now = async || send(&app, "GET", uri, &admin).await.1;
    assert_eq!(
        now().await,
        json!({"from": null, "trash_collected": false, "seen": null, "in_library": ["12.5"],
            "last_in_volumes": "11"})
    );
    let on = json!({"from": "012", "trash_collected": true});
    assert_eq!(put(uri, &alice, on.clone()).await, StatusCode::FORBIDDEN);
    assert_eq!(put(uri, &admin, on.clone()).await, StatusCode::NO_CONTENT);
    let saved = now().await;
    assert_eq!(
        (&saved["from"], &saved["trash_collected"]),
        (&json!("12"), &json!(true))
    );
    let list = send(&app, "GET", "/api/v1/wanted/comics", &admin).await.1;
    assert_eq!(
        (&list[0]["chapters_from"], &list[0]["in_library"]),
        (&json!("12"), &json!(["2"]))
    );
    for bad in ["-1", "ten", "", "10000", "NaN"] {
        let body = json!({"from": bad, "trash_collected": true});
        assert_eq!(
            put(uri, &admin, body).await,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let off = json!({"from": null, "trash_collected": false});
    assert_eq!(put(uri, &admin, off).await, StatusCode::NO_CONTENT);
    assert_eq!(now().await["from"], Value::Null);
    let other = "/api/v1/wanted/comics/8/chapters";
    assert_eq!(put(other, &admin, on).await, StatusCode::NOT_FOUND);
    assert_eq!(
        send(&app, "GET", other, &admin).await.0,
        StatusCode::NOT_FOUND
    );
}
