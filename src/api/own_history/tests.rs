use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// Two people, each with viewings begun at 100, 200 and 300 seconds and a sitting at 250.
async fn people() -> (SqlitePool, Router, [String; 2]) {
    let pool = crate::db::open_in_memory().await;
    let mut tokens = Vec::new();
    for name in ["alice", "bob"] {
        let user = auth::testing::user(&pool, name, name == "bob").await;
        for second in [100, 200, 300] {
            sqlx::query(
                "INSERT INTO watch_history (user_id, file_id, started_at, last_at, played_ms,
                     position_seconds, finished) VALUES (?1, 1, ?2, ?2, 0, 0, 0)",
            )
            .bind(user.id)
            .bind(second * 1000)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at,
                 last_at, read_ms, from_progression, progression, furthest)
             VALUES (?, 1, 1, '', 250000, 250000, 0, 0, 0, 0)",
        )
        .bind(user.id)
        .execute(&pool)
        .await
        .unwrap();
        let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
        tokens.push(token.unwrap().1);
    }
    let app = routes(pool.clone());
    (pool, app, tokens.try_into().unwrap())
}

async fn send(
    app: &Router,
    token: &str,
    (method, query): (&str, &str),
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(format!("/api/v1/me/history{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let said = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, said)
}

fn all_of_it(keeping: bool) -> Value {
    json!({ "keeping": keeping, "viewings": 3, "sittings": 1, "since": 100 })
}

#[tokio::test]
async fn each_person_turns_their_own_off_and_on() {
    let (_pool, app, [alice, bob]) = people().await;
    let show = ("GET", "");
    assert_eq!(send(&app, &alice, show, None).await.1, all_of_it(true));
    let off = Some(json!({ "keeping": false }));
    let (status, said) = send(&app, &alice, ("PUT", ""), off).await;
    assert_eq!((status, said), (StatusCode::OK, all_of_it(false)));
    assert_eq!(send(&app, &alice, show, None).await.1, all_of_it(false));
    assert_eq!(send(&app, &bob, show, None).await.1, all_of_it(true));
    let on = Some(json!({ "keeping": true }));
    assert_eq!(send(&app, &alice, ("PUT", ""), on).await.1, all_of_it(true));
}

#[tokio::test]
async fn a_range_or_all_of_ones_own_is_deleted() {
    let (_pool, app, [alice, bob]) = people().await;
    let range = send(&app, &alice, ("DELETE", "?from=200&to=300"), None).await;
    assert_eq!(range, (StatusCode::OK, json!({ "deleted": 2 })));
    let left = json!({ "keeping": true, "viewings": 2, "sittings": 0, "since": 100 });
    assert_eq!(send(&app, &alice, ("GET", ""), None).await.1, left);
    let all = send(&app, &alice, ("DELETE", "?all=true"), None).await;
    assert_eq!(all.1, json!({ "deleted": 2 }));
    let none = json!({ "keeping": true, "viewings": 0, "sittings": 0, "since": null });
    assert_eq!(send(&app, &alice, ("GET", ""), None).await.1, none);
    // An admin's is untouched, and theirs alone too.
    assert_eq!(send(&app, &bob, ("GET", ""), None).await.1, all_of_it(true));
}

#[tokio::test]
async fn a_question_that_isnt_clear_deletes_nothing() {
    let (_pool, app, [alice, _]) = people().await;
    for query in [
        "",
        "?all=false",
        "?all=true&from=1",
        "?from=300&to=200",
        "?from=200&to=200",
        "?form=200",
        "?all=true&form=200",
    ] {
        let (status, _) = send(&app, &alice, ("DELETE", query), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    assert_eq!(
        send(&app, &alice, ("GET", ""), None).await.1,
        all_of_it(true)
    );
}
