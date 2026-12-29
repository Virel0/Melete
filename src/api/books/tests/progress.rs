//! Each person's place in a book or comic: kept, newest first, only in what they may see.

use super::text::book;
use super::*;

pub(super) async fn send(
    app: &axum::Router,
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

const BOOK: &str = "/api/v1/books/editions/1/progress";

fn at(href: &str, total: f64, updated: Option<i64>) -> Value {
    json!({
        "href": href, "progression": 0.5, "totalProgression": total,
        "title": "Arrakis", "text": "a very delicate time", "updated": updated,
        "device": "Living room iPad"
    })
}

#[tokio::test]
async fn a_place_is_kept_and_the_newest_wins() {
    let (app, token, ..) = book().await;
    assert_eq!(get(&app, &token, BOOK).await.0, StatusCode::NOT_FOUND);
    let (status, written) = send(
        &app,
        &token,
        "PUT",
        BOOK,
        at("chapters/c001.json", 0.8, Some(2_000)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        written,
        json!({
            "locator": {
                "href": "chapters/c001.json", "progression": 0.5, "totalProgression": 0.8,
                "title": "Arrakis", "text": "a very delicate time", "updated": 2_000,
                "device": "Living room iPad"
            },
            "saved": true
        })
    );
    // An older place from another device isn't kept: it's told where the newest is.
    let (_, older) = send(
        &app,
        &token,
        "PUT",
        BOOK,
        at("chapters/c000.json", 0.1, Some(1_000)),
    )
    .await;
    assert_eq!(older["saved"], false);
    assert_eq!(older["locator"]["href"], "chapters/c001.json");
    assert_eq!(get(&app, &token, BOOK).await.1, written["locator"]);
    // A newer one is, and without a time it's now.
    let (_, newer) = send(
        &app,
        &token,
        "PUT",
        BOOK,
        json!({
            "href": "chapters/c000.json", "progression": 0, "totalProgression": 0.1
        }),
    )
    .await;
    assert_eq!(newer["saved"], true);
    let now = crate::db::unix_now() * 1000;
    let updated = newer["locator"]["updated"].as_i64().unwrap();
    assert!((now - 5_000..=now).contains(&updated), "{updated}");
    assert_eq!(newer["locator"]["title"], Value::Null);
    let (_, list) = get(&app, &token, "/api/v1/books/progress").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["edition"], "1");
    assert_eq!(list[0]["href"], "chapters/c000.json");
}

#[tokio::test]
async fn a_clock_ahead_is_taken_as_now() {
    let (app, token, ..) = book().await;
    let far = (crate::db::unix_now() + 86_400) * 1000;
    let (_, written) = send(
        &app,
        &token,
        "PUT",
        BOOK,
        at("chapters/c000.json", 0.1, Some(far)),
    )
    .await;
    let updated = written["locator"]["updated"].as_i64().unwrap();
    assert!(updated < far - 3_600_000, "{updated}");
    // So a place written after it, by a device whose clock is right, still wins.
    let (_, next) = send(
        &app,
        &token,
        "PUT",
        BOOK,
        at("chapters/c001.json", 0.9, None),
    )
    .await;
    assert_eq!(next["saved"], true);
}

#[tokio::test]
async fn only_places_in_the_edition_are_kept() {
    let (app, token, ..) = book().await;
    for body in [
        at("chapters/c002.json", 0.5, None),
        at("chapters/c0.json", 0.5, None),
        at("p000.jpg", 0.5, None),
        at("../manifest.json", 0.5, None),
        at("chapters/c000.json", 1.5, None),
        at("chapters/c000.json", -0.1, None),
        at("chapters/c000.json", 0.5, Some(-1)),
        json!({"href": "chapters/c000.json", "progression": 0.5, "totalProgression": 0.5,
               "text": "x".repeat(1_001)}),
        json!({"href": "chapters/c000.json", "progression": 0.5}),
    ] {
        let (status, _) = send(&app, &token, "PUT", BOOK, body.clone()).await;
        assert!(
            status.is_client_error() && status != StatusCode::NOT_FOUND,
            "{body}: {status}"
        );
    }
    assert_eq!(get(&app, &token, BOOK).await.0, StatusCode::NOT_FOUND);
    // A comic's place is a page it has.
    let (app, token, ..) = comics().await;
    let uri = "/api/v1/books/editions/1/progress";
    assert_eq!(
        send(&app, &token, "PUT", uri, at("p001.jpg", 1.0, None))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send(&app, &token, "PUT", uri, at("p002.jpg", 1.0, None))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn places_are_each_persons_and_only_in_what_they_may_see() {
    let (app, token, pool, ..) = book().await;
    send(
        &app,
        &token,
        "PUT",
        BOOK,
        at("chapters/c001.json", 0.8, None),
    )
    .await;
    let other = crate::auth::testing::user(&pool, "other", false).await;
    let (_, other_token) =
        crate::auth::issue_token(&pool, other.id, crate::auth::TokenKind::Session, "t")
            .await
            .unwrap();
    assert_eq!(get(&app, &other_token, BOOK).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get(&app, &other_token, "/api/v1/books/progress").await.1,
        json!([])
    );
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    set_restriction(
        &pool,
        reader,
        Some(&Restriction {
            libraries: None,
            max_age: Some(18),
        }),
    )
    .await
    .unwrap();
    assert_eq!(get(&app, &token, BOOK).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        send(
            &app,
            &token,
            "PUT",
            BOOK,
            at("chapters/c000.json", 0.1, None)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, &token, "/api/v1/books/progress").await.1,
        json!([])
    );
}

#[tokio::test]
async fn a_place_needs_only_what_its_documented_body_requires() {
    let (app, token, ..) = book().await;
    let least = json!({"href": "chapters/c000.json", "progression": 0.1, "totalProgression": 0.05});
    let (status, written) = send(&app, &token, "PUT", BOOK, least.clone()).await;
    assert_eq!((status, &written["saved"]), (StatusCode::OK, &json!(true)));
    // The body the contract gives for writing a place requires no more than that.
    let spec: Value = serde_json::from_str(crate::api::OPENAPI).unwrap();
    let body = &spec["paths"]["/api/v1/books/editions/{id}/progress"]["put"]["requestBody"]["content"]
        ["application/json"]["schema"]["$ref"];
    let name = body.as_str().unwrap().rsplit('/').next().unwrap();
    let required = spec["components"]["schemas"][name]["required"]
        .as_array()
        .unwrap()
        .clone();
    for field in &required {
        assert!(
            least.get(field.as_str().unwrap()).is_some(),
            "{name} requires {field}"
        );
    }
}

#[tokio::test]
async fn each_place_moves_the_sitting_on_even_one_too_old_to_be_kept() {
    let (app, token, pool, ..) = book().await;
    let put = async |device: &str, total: f64, updated: i64| {
        let mut place = at("chapters/c000.json", total, Some(updated));
        place["device"] = json!(device);
        assert_eq!(
            send(&app, &token, "PUT", BOOK, place).await.0,
            StatusCode::OK
        );
    };
    put("Living room iPad", 0.1, 5_000_000).await;
    put("Living room iPad", 0.2, 5_060_000).await;
    // Read before that on another device, which only now says so.
    put("Phone", 0.05, 1_000_000).await;
    let sittings: Vec<(String, i64, i64, f64)> = sqlx::query_as(
        "SELECT device, started_at, read_ms, furthest FROM reading_history ORDER BY started_at",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        sittings,
        [
            ("Phone".to_owned(), 1_000_000, 0, 0.05),
            ("Living room iPad".to_owned(), 5_000_000, 60_000, 0.2)
        ]
    );
}

#[tokio::test]
async fn a_place_sent_again_after_its_history_was_deleted_doesnt_bring_it_back() {
    let (app, token, pool, ..) = book().await;
    let place = at("chapters/c000.json", 0.2, Some(5_000_000));
    send(&app, &token, "PUT", BOOK, place.clone()).await;
    let user: i64 = sqlx::query_scalar("SELECT user_id FROM reading_history")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        crate::own_history::forget(&pool, user, None, None)
            .await
            .unwrap(),
        1
    );
    let (status, _) = send(&app, &token, "PUT", BOOK, place).await;
    assert_eq!(status, StatusCode::OK);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM reading_history")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
