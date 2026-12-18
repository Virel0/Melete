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
