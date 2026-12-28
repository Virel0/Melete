use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{Request, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn documented(schema: &str) -> BTreeSet<String> {
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    spec["components"]["schemas"][schema]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

fn fields(value: &Value) -> BTreeSet<String> {
    value.as_object().unwrap().keys().cloned().collect()
}

async fn tokens(pool: &SqlitePool) -> (String, String) {
    let admin = crate::auth::testing::user(pool, "admin", true).await;
    let alice = crate::auth::testing::user(pool, "alice", false).await;
    let token = |id| async move {
        auth::issue_token(pool, id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1
    };
    (token(admin.id).await, token(alice.id).await)
}

#[tokio::test]
async fn admins_rank_the_formats_taken_and_never_mobi_or_azw3() {
    let pool = crate::db::open_in_memory().await;
    let (admin, alice) = tokens(&pool).await;
    let app = routes(pool.clone());
    let uri = "/api/v1/requests/settings/book-releases";
    assert_eq!(
        send(&app, "GET", uri, &alice, Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, rules) = send(&app, "GET", uri, &admin, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fields(&rules), documented("BookReleaseRules"));
    assert_eq!(rules["books"], json!(["EPUB", "PDF"]));
    let mine = json!({
        "books": ["EPUB"],
        "audiobooks": ["MP3", "M4B"],
        "comics": ["CBR", "CBZ"],
        "colour_fallback": true
    });
    assert_eq!(
        send(&app, "PUT", uri, &alice, mine.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(&app, "PUT", uri, &admin, mine.clone()).await,
        (StatusCode::OK, mine.clone())
    );
    for books in [json!(["EPUB", "MOBI"]), json!(["AZW3"]), json!([])] {
        let bad = json!({"books": books, "audiobooks": ["M4B"], "comics": ["CBZ"], "colour_fallback": false});
        let (status, body) = send(&app, "PUT", uri, &admin, bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{books}");
        assert!(body["error"].as_str().unwrap().starts_with("books ranks"));
    }
    assert_eq!(send(&app, "GET", uri, &admin, Value::Null).await.1, mine);
}

#[tokio::test]
async fn admins_see_why_a_release_name_is_taken_or_not_for_a_wanted_book_or_comic() {
    let pool = crate::db::open_in_memory().await;
    let (admin, alice) = tokens(&pool).await;
    sqlx::raw_sql(
        "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:x', 1, 0);
         INSERT INTO wanted_comics (id, title, key, manga, colour, monitored, wants, follow_new,
             added_at) VALUES (7, 'Berserk', 'berserk', 1, 'colour', 1, 'all', 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone());
    let book = "/api/v1/wanted/books/4/release?name=Frank%20Herbert%20-%20Dune%20MOBI";
    assert_eq!(
        send(&app, "GET", book, &alice, Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, decision) = send(&app, "GET", book, &admin, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fields(&decision), documented("BookReleaseDecision"));
    assert_eq!(
        (&decision["accepted"], &decision["reasons"]),
        (&json!(false), &json!(["MOBI is never taken"]))
    );
    let epub = "/api/v1/wanted/books/4/release?name=Frank%20Herbert%20-%20Dune%20EPUB";
    assert_eq!(
        send(&app, "GET", epub, &admin, Value::Null).await.1["accepted"],
        true
    );
    let plain = "/api/v1/wanted/comics/7/release?name=Berserk%20v01%20cbz";
    let (_, decision) = send(&app, "GET", plain, &admin, Value::Null).await;
    assert_eq!(fields(&decision), documented("BookReleaseDecision"));
    assert_eq!(
        decision["reasons"],
        json!(["it isn't coloured, and the manga is wanted in colour"])
    );
    let coloured = "/api/v1/wanted/comics/7/release?name=Berserk%20(Colored)%20v01-v03%20cbz";
    let (_, decision) = send(&app, "GET", coloured, &admin, Value::Null).await;
    assert_eq!(
        (
            &decision["accepted"],
            &decision["volumes"],
            &decision["format"]
        ),
        (&json!(true), &json!(["1", "2", "3"]), &json!("CBZ"))
    );
    for (uri, status) in [
        (
            "/api/v1/wanted/books/9/release?name=x",
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/wanted/comics/4/release?name=x",
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/wanted/books/4/release?name=%20",
            StatusCode::BAD_REQUEST,
        ),
    ] {
        assert_eq!(
            send(&app, "GET", uri, &admin, Value::Null).await.0,
            status,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn admins_turn_upgrades_on_and_off() {
    let pool = crate::db::open_in_memory().await;
    let (admin, alice) = tokens(&pool).await;
    let app = routes(pool.clone());
    let uri = "/api/v1/requests/settings/book-upgrades";
    for (method, body) in [("GET", Value::Null), ("PUT", json!({"on": true}))] {
        let refused = send(&app, method, uri, &alice, body).await.0;
        assert_eq!(refused, StatusCode::FORBIDDEN);
    }
    let (status, off) = send(&app, "GET", uri, &admin, Value::Null).await;
    assert_eq!((status, &off), (StatusCode::OK, &json!({"on": false})));
    assert_eq!(fields(&off), documented("BookUpgrades"));
    for on in [json!({"on": true}), json!({"on": false})] {
        let saved = send(&app, "PUT", uri, &admin, on.clone()).await;
        assert_eq!(saved, (StatusCode::OK, on.clone()));
        assert_eq!(send(&app, "GET", uri, &admin, Value::Null).await.1, on);
    }
}
