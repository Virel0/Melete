use axum::body::Body;
use axum::extract::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;

async fn token(pool: &SqlitePool, user: i64) -> String {
    crate::auth::issue_token(pool, user, crate::auth::TokenKind::Session, "browser")
        .await
        .unwrap()
        .1
}

async fn send(
    app: &Router,
    token: &str,
    method: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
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
async fn members_make_list_rename_and_delete_their_parties() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'Show/e1.mkv', 1, 0, 1, 1, 1, 1, 1),
             (2, 1, 'Show/e2.mkv', 1, 0, 1, 1, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice_id = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob_id = crate::auth::testing::user(&pool, "bob", false).await.id;
    let (alice, bob) = (token(&pool, alice_id).await, token(&pool, bob_id).await);
    let app = routes(pool.clone());

    let (status, made) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": "Friday"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["name"], "Friday");
    assert_eq!(made["owner"], "alice");
    assert_eq!(made["you_made_it"], true);
    assert_eq!(made["place"], Value::Null);
    assert_eq!(made["history"], json!([]));
    assert_eq!(made["people"][0]["username"], "alice");
    let id = made["id"].as_i64().unwrap();
    let one = format!("/api/v1/parties/{id}");

    let (status, _) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": " "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Bob isn't in it: it isn't listed for him, and it's not there to him.
    let (_, listed) = send(&app, &bob, "GET", "/api/v1/parties", Value::Null).await;
    assert_eq!(listed, json!([]));
    let (status, _) = send(&app, &bob, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Once he's been in it, he sees it and where it got to, but can't rename or delete it.
    sqlx::query("INSERT INTO party_people (party_id, user_id, added_at) VALUES (?, ?, 0)")
        .bind(id)
        .bind(bob_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO party_progress (party_id, file_id, position_seconds, watched, updated_at)
         VALUES (?, 1, 0, 1, 100)",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, listed) = send(&app, &bob, "GET", "/api/v1/parties", Value::Null).await;
    assert_eq!(listed[0]["you_made_it"], false);
    assert_eq!(listed[0]["place"]["file_id"], 2);
    assert_eq!(listed[0]["place"]["kind"], "next");
    assert_eq!(listed[0]["last_watched_at"], 100);
    let (status, shown) = send(&app, &bob, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(shown["history"][0]["file_id"], 1);
    assert_eq!(shown["history"][0]["kind"], "watched");
    assert_eq!(shown["up_next"][0]["episode"], 2);
    let (status, _) = send(&app, &bob, "PATCH", &one, json!({"name": "Bob's"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, &bob, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, renamed) = send(&app, &alice, "PATCH", &one, json!({"name": "Saturday"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Saturday");
    let (status, _) = send(&app, &alice, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, &alice, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
