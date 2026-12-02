use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::db;

async fn token(pool: &SqlitePool, name: &str) -> String {
    let password = auth::generate_password().unwrap();
    let user = auth::create_user(pool, name, password, false)
        .await
        .unwrap()
        .unwrap();
    auth::issue_token(pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

async fn send(app: &Router, token: &str, method: &str, body: Option<Value>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri("/api/v1/me/playback")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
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
async fn the_next_episode_starts_by_itself_after_ten_seconds_until_a_user_says_otherwise() {
    let pool = db::open_in_memory().await;
    let app = routes(pool.clone());
    let viewer = token(&pool, "viewer").await;
    let other = token(&pool, "other").await;
    let defaults = json!({ "autoplay_next": true, "countdown_seconds": 10,
                           "hero_trailers": "large_screens", "auto_skip": false });
    assert_eq!(
        send(&app, &viewer, "GET", None).await,
        (StatusCode::OK, defaults.clone())
    );

    let off = json!({ "autoplay_next": false });
    let (status, body) = send(&app, &viewer, "PUT", Some(off)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({ "autoplay_next": false, "countdown_seconds": 10,
                "hero_trailers": "large_screens", "auto_skip": false })
    );
    // A field left out keeps its value.
    let longer = json!({ "countdown_seconds": 25 });
    send(&app, &viewer, "PUT", Some(longer)).await;
    assert_eq!(
        send(&app, &viewer, "GET", None).await.1,
        json!({ "autoplay_next": false, "countdown_seconds": 25,
                "hero_trailers": "large_screens", "auto_skip": false })
    );
    // Each user's own.
    assert_eq!(send(&app, &other, "GET", None).await.1, defaults);
}

#[test]
fn the_answer_carries_exactly_the_documented_fields() {
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schema = &spec["components"]["schemas"]["PlaybackPreferences"]["properties"];
    let documented: Vec<&String> = schema.as_object().unwrap().keys().collect();
    let answer = serde_json::to_value(Playback::default()).unwrap();
    let given: Vec<&String> = answer.as_object().unwrap().keys().collect();
    assert_eq!(given, documented);
}

#[tokio::test]
async fn a_countdown_out_of_range_or_an_unknown_field_is_refused_and_nothing_changes() {
    let pool = db::open_in_memory().await;
    let app = routes(pool.clone());
    let viewer = token(&pool, "viewer").await;
    for wrong in [
        json!({ "countdown_seconds": 4 }),
        json!({ "countdown_seconds": 31 }),
        json!({ "autoplay_next": false, "countdown_seconds": 0 }),
    ] {
        let (status, body) = send(&app, &viewer, "PUT", Some(wrong)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("5 to 30"),
            "{body}"
        );
    }
    let (status, _) = send(&app, &viewer, "PUT", Some(json!({ "autoplay": false }))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        send(&app, &viewer, "GET", None).await.1,
        json!({ "autoplay_next": true, "countdown_seconds": 10,
                "hero_trailers": "large_screens", "auto_skip": false })
    );
    // The bounds themselves are kept.
    for seconds in [5, 30] {
        let body = json!({ "countdown_seconds": seconds });
        let (status, body) = send(&app, &viewer, "PUT", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["countdown_seconds"], json!(seconds));
    }
}

#[tokio::test]
async fn the_hero_plays_trailers_on_large_screens_until_a_user_says_otherwise() {
    let pool = db::open_in_memory().await;
    let app = routes(pool.clone());
    let viewer = token(&pool, "viewer").await;
    assert_eq!(
        send(&app, &viewer, "GET", None).await.1["hero_trailers"],
        "large_screens"
    );
    for where_ in ["everywhere", "off"] {
        let body = json!({ "hero_trailers": where_ });
        let (status, kept) = send(&app, &viewer, "PUT", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{kept}");
        assert_eq!(kept["hero_trailers"], where_);
        assert_eq!(kept["autoplay_next"], true, "the rest kept");
    }
    let (status, body) = send(
        &app,
        &viewer,
        "PUT",
        Some(json!({ "hero_trailers": "phones" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("off, large_screens, everywhere")
    );
    assert_eq!(
        send(&app, &viewer, "GET", None).await.1["hero_trailers"],
        "off"
    );
}

#[tokio::test]
async fn recaps_intros_and_previews_are_skipped_by_themselves_only_once_a_user_asks() {
    let pool = db::open_in_memory().await;
    let app = routes(pool.clone());
    let viewer = token(&pool, "viewer").await;
    let other = token(&pool, "other").await;
    assert_eq!(send(&app, &viewer, "GET", None).await.1["auto_skip"], false);

    let (status, kept) = send(&app, &viewer, "PUT", Some(json!({ "auto_skip": true }))).await;
    assert_eq!(status, StatusCode::OK, "{kept}");
    assert_eq!(kept["auto_skip"], true);
    assert_eq!(kept["autoplay_next"], true, "the rest kept");
    // A change that leaves it out keeps it, and it's each user's own.
    send(
        &app,
        &viewer,
        "PUT",
        Some(json!({ "countdown_seconds": 20 })),
    )
    .await;
    assert_eq!(send(&app, &viewer, "GET", None).await.1["auto_skip"], true);
    assert_eq!(send(&app, &other, "GET", None).await.1["auto_skip"], false);

    let (status, _) = send(&app, &viewer, "PUT", Some(json!({ "auto_skip": "yes" }))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(send(&app, &viewer, "GET", None).await.1["auto_skip"], true);
    send(&app, &viewer, "PUT", Some(json!({ "auto_skip": false }))).await;
    assert_eq!(send(&app, &viewer, "GET", None).await.1["auto_skip"], false);
}

#[tokio::test]
async fn recaps_are_offered_by_hand_until_each_user_says_otherwise() {
    let pool = db::open_in_memory().await;
    let app = routes(pool.clone());
    let viewer = token(&pool, "viewer").await;
    let other = token(&pool, "other").await;
    let recaps = |token: String, body: Option<Value>| {
        let app = app.clone();
        async move {
            let method = if body.is_some() { "PUT" } else { "GET" };
            let request = Request::builder()
                .method(method)
                .uri("/api/v1/me/playback/recaps")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let manual = json!({ "recaps": "manual" });
    assert_eq!(
        recaps(viewer.clone(), None).await,
        (StatusCode::OK, manual.clone())
    );
    for way in ["off", "automatic"] {
        let body = json!({ "recaps": way });
        assert_eq!(
            recaps(viewer.clone(), Some(body.clone())).await,
            (StatusCode::OK, body.clone())
        );
        assert_eq!(recaps(viewer.clone(), None).await.1, body);
    }
    // Each user's own, and apart from the rest of the playback preferences.
    assert_eq!(recaps(other.clone(), None).await.1, manual);
    let playback = send(&app, &viewer, "GET", None).await.1;
    assert_eq!(playback["auto_skip"], false);
    assert_eq!(playback.get("recaps"), None);
    recaps(viewer.clone(), Some(json!({ "recaps": "off" }))).await;
    send(&app, &viewer, "PUT", Some(json!({ "auto_skip": true }))).await;
    assert_eq!(
        recaps(viewer.clone(), None).await.1,
        json!({ "recaps": "off" })
    );
    // Anything else is refused, and nothing changes.
    for wrong in [
        json!({ "recaps": "always" }),
        json!({ "recaps": "manual", "x": 1 }),
    ] {
        let (status, _) = recaps(viewer.clone(), Some(wrong)).await;
        assert!(status.is_client_error(), "{status}");
    }
    let (_, body) = recaps(viewer.clone(), Some(json!({ "recaps": "sometimes" }))).await;
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("off, manual, automatic"),
        "{body}"
    );
    assert_eq!(recaps(viewer, None).await.1, json!({ "recaps": "off" }));
    // A user who only ever set this one keeps the other defaults.
    recaps(other.clone(), Some(json!({ "recaps": "automatic" }))).await;
    assert_eq!(
        send(&app, &other, "GET", None).await.1,
        json!({ "autoplay_next": true, "countdown_seconds": 10,
                "hero_trailers": "large_screens", "auto_skip": false })
    );
}

#[test]
fn the_recaps_answer_carries_exactly_the_documented_fields() {
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schema = &spec["components"]["schemas"]["RecapPreference"]["properties"];
    let documented: Vec<&String> = schema.as_object().unwrap().keys().collect();
    let answer = serde_json::to_value(Recaps {
        recaps: "off".into(),
    })
    .unwrap();
    let given: Vec<&String> = answer.as_object().unwrap().keys().collect();
    assert_eq!(given, documented);
    let ways = &spec["components"]["schemas"]["RecapPreference"]["properties"]["recaps"]["enum"];
    assert_eq!(ways, &json!(RECAPS));
}

#[tokio::test]
async fn users_keep_what_they_had_with_recaps_when_the_setting_comes_in() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(SqliteConnectOptions::new().in_memory(true))
        .await
        .unwrap();
    let all = sqlx::migrate!();
    let adding = all
        .iter()
        .find(|m| m.description == "recaps")
        .unwrap()
        .version;
    let before = Migrator {
        migrations: all
            .migrations
            .iter()
            .filter(|m| m.version < adding)
            .cloned()
            .collect(),
        ..Migrator::DEFAULT
    };
    before.run(&pool).await.unwrap();
    let mut ids = Vec::new();
    for name in ["skips", "presses", "new"] {
        let password = auth::generate_password().unwrap();
        let user = auth::create_user(&pool, name, password, false)
            .await
            .unwrap()
            .unwrap();
        ids.push(user.id);
    }
    sqlx::query(
        "INSERT INTO user_playback (user_id, auto_skip, updated_at) VALUES (?, 1, 0), (?, 0, 0)",
    )
    .bind(ids[0])
    .bind(ids[1])
    .execute(&pool)
    .await
    .unwrap();
    all.run(&pool).await.unwrap();
    assert_eq!(recaps(&pool, ids[0]).await.unwrap().recaps, "automatic");
    assert_eq!(recaps(&pool, ids[1]).await.unwrap().recaps, "manual");
    // A row made later by another preference starts on manual too.
    set_playback(&pool, ids[2], &Playback::default())
        .await
        .unwrap();
    assert_eq!(recaps(&pool, ids[2]).await.unwrap().recaps, "manual");
}
