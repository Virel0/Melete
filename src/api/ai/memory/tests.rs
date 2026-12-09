use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::ai::fake;

async fn token(pool: &SqlitePool, user: i64) -> String {
    crate::auth::issue_token(pool, user, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

/// Five movies the model always suggests, in order; Alice's and Bob's tokens.
async fn setup() -> (SqlitePool, Router, String, String, i64) {
    let pool = crate::db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let bob = crate::auth::testing::user(&pool, "bob", false).await;
    let (alice_token, bob_token) = (token(&pool, alice.id).await, token(&pool, bob.id).await);
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year,
             seen_generation, match_status) VALUES
             (1, 1, 'Heat', 'Heat', 1995, 1, 'unmatched'),
             (2, 1, 'Ronin', 'Ronin', 1998, 1, 'unmatched'),
             (3, 1, 'Thief', 'Thief', 1981, 1, 'unmatched'),
             (4, 1, 'Collateral', 'Collateral', 2004, 1, 'unmatched'),
             (5, 1, 'Drive', 'Drive', 2011, 1, 'unmatched');
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES
             (40, 1, 'Collateral/c.mkv', 1, 1, 4, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (fake, api) = fake::start().await;
    *fake.content.lock().unwrap() = r#"{"titles": [
        {"title": "Heat", "year": 1995}, {"title": "Ronin", "year": 1998},
        {"title": "Thief", "year": 1981}, {"title": "Collateral", "year": 2004},
        {"title": "Drive", "year": 2011}
    ]}"#
    .into();
    let app = super::super::routes(pool.clone(), Some(Arc::new(fake::client(&api))));
    (pool, app, alice_token, bob_token, alice.id)
}

async fn call(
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

async fn search(app: &Router, token: &str, query: &str) -> (Vec<i64>, Value) {
    let (status, body) = call(
        app,
        token,
        "POST",
        "/api/v1/ai/search",
        json!({ "kind": "movies", "query": query }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ids = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    (ids, body["search"].clone())
}

#[tokio::test]
async fn what_someone_opened_and_watched_comes_up_in_their_next_same_search() {
    let (pool, app, alice, bob, alice_id) = setup().await;
    let (ids, search_id) = search(&app, &alice, "tense night-time heists").await;
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    let search_id = search_id
        .as_i64()
        .expect("a search id with search memory on");
    let uri = format!("/api/v1/ai/search/{search_id}/opened");
    let (status, _) = call(&app, &alice, "POST", &uri, json!({ "id": 4 })).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Bob can't say what Alice opened, and a title the search didn't give isn't kept.
    let (status, _) = call(&app, &bob, "POST", &uri, json!({ "id": 4 })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, &alice, "POST", &uri, json!({ "id": 9 })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // She watched 20 minutes of it (as her player reports progress).
    crate::search_memory::played(&pool, alice_id, 40, 1_200.0, false, unix_now())
        .await
        .unwrap();

    let (ids, _) = search(&app, &alice, "Tense night time heists").await;
    assert_eq!(ids, [4, 1, 2, 3, 5]);
    let (ids, _) = search(&app, &bob, "tense night-time heists").await;
    assert_eq!(
        ids,
        [1, 2, 3, 4, 5],
        "Alice's choices never move Bob's results"
    );

    // She clears hers: the order is the search's again.
    let (status, _) = call(
        &app,
        &alice,
        "DELETE",
        "/api/v1/me/search-memory",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (ids, _) = search(&app, &alice, "tense night-time heists").await;
    assert_eq!(ids, [1, 2, 3, 4, 5]);
}

#[tokio::test]
async fn turned_off_nothing_is_kept_or_moved() {
    let (pool, app, alice, _, alice_id) = setup().await;
    let (_, search_id) = search(&app, &alice, "heists").await;
    let search_id = search_id.as_i64().unwrap();
    let uri = format!("/api/v1/ai/search/{search_id}/opened");
    call(&app, &alice, "POST", &uri, json!({ "id": 5 })).await;
    crate::search_memory::played(&pool, alice_id, 40, 1_200.0, false, unix_now())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_SEARCH_MEMORY', 'off', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (ids, search_id) = search(&app, &alice, "heists").await;
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(search_id, Value::Null);
    let (status, _) = call(&app, &alice, "POST", &uri, json!({ "id": 5 })).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM search_memory")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        kept, 1,
        "only the search from before it was turned off, until the next tidy"
    );
}
