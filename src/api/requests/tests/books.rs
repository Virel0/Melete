//! Book, audiobook and comic requests are listed and streamed only to a client that asks for
//! their kinds, so apps that know only films and music see what they always saw.

use std::collections::BTreeSet;

use super::*;

/// The fields a schema documents.
fn documented(spec: &Value, schema: &str) -> BTreeSet<String> {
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

#[tokio::test]
async fn book_requests_are_listed_and_streamed_only_to_clients_asking_for_them() {
    let pool = db::open_in_memory().await;
    let alice = token(&pool, "alice", false).await;
    sqlx::raw_sql(
        "INSERT INTO requests (id, user_id, kind, tmdb_id, title, author, volumes, follow, manga,
             colour, state, created_at) VALUES
             (1, 1, 'movie', 603, 'The Matrix', NULL, NULL, NULL, NULL, NULL, 'requested', 0),
             (2, 1, 'book', NULL, 'Piranesi', 'Susanna Clarke', NULL, NULL, NULL, NULL,
              'requested', 1),
             (3, 1, 'comic', NULL, 'Frieren', NULL, '[\"1\",\"2\"]', 0, 1, 'colour',
              'requested', 2);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone(), None, Sources::default());
    let spec: Value = serde_json::from_str(include_str!("../../openapi.json")).unwrap();

    // Apps that know only films and music see what they always saw.
    let (_, page) = send(&app, "GET", "/api/v1/requests", &alice, None).await;
    assert_eq!(
        (&page["total"], &page["items"][0]["kind"]),
        (&json!(1), &json!("movie"))
    );
    assert_eq!(fields(&page["items"][0]), documented(&spec, "Request"));

    let (_, page) = send(
        &app,
        "GET",
        "/api/v1/requests?kinds=book,comic",
        &alice,
        None,
    )
    .await;
    let kinds: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["comic", "book"]);
    let comic = &page["items"][0];
    assert_eq!(fields(comic), documented(&spec, "BookRequest"));
    assert_eq!(
        (
            &comic["service"],
            &comic["volumes"],
            &comic["colour"],
            &comic["author"]
        ),
        (
            &json!("manga"),
            &json!(["1", "2"]),
            &json!("colour"),
            &Value::Null
        )
    );
    assert_eq!(page["items"][1]["service"], "books");
    let (status, _) = send(&app, "GET", "/api/v1/requests?kinds=poem", &alice, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, one) = send(&app, "GET", "/api/v1/requests/2", &alice, None).await;
    assert_eq!(one["author"], "Susanna Clarke", "one asked for by id");

    for (uri, kinds) in [
        ("/api/v1/requests/events", vec!["movie"]),
        (
            "/api/v1/requests/events?kinds=movie,book",
            vec!["book", "movie"],
        ),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {alice}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let first = response.into_body().frame().await.unwrap().unwrap();
        let first = String::from_utf8(first.into_data().unwrap().to_vec()).unwrap();
        let data = first
            .trim_start_matches("event: requests\ndata: ")
            .trim_end();
        let sent: Vec<Value> = serde_json::from_str(data).unwrap();
        let sent: Vec<&str> = sent.iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(sent, kinds, "{uri}");
    }
}

#[tokio::test]
async fn admin_health_counts_only_the_requests_apps_list() {
    let pool = db::open_in_memory().await;
    token(&pool, "alice", false).await;
    sqlx::raw_sql(
        "INSERT INTO requests (user_id, kind, tmdb_id, title, author, state, created_at) VALUES
             (1, 'movie', 603, 'The Matrix', NULL, 'requested', 0),
             (1, 'book', NULL, 'Piranesi', 'Susanna Clarke', 'requested', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let health = crate::admin_health::check(&pool).await.unwrap();
    let requests = health.areas.iter().find(|a| a.area == "requests").unwrap();
    let counts: Vec<i64> = requests
        .findings
        .iter()
        .filter(|f| f.code == "requests_waiting")
        .map(|f| f.count)
        .collect();
    assert_eq!(counts, [1]);
}
