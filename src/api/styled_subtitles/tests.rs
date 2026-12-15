use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::styled_subtitles::tests::{World, world};

async fn call(app: &Router, token: &str, method: &str, uri: &str) -> (StatusCode, Value) {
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

async fn token(pool: &SqlitePool, name: &str, admin: bool) -> String {
    let user = auth::testing::user(pool, name, admin).await;
    auth::issue_token(pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

fn app(world: &World) -> Router {
    routes(world.pool.clone(), world.tools.subtitles.parent().unwrap())
}

/// Keeps styled subtitles for file 2 as a fetch keeps them.
async fn kept(world: &World) {
    let kept = crate::styled_subtitles::Kept {
        file_id: 2,
        size: 7,
        modified_at: 9,
        language: "en".into(),
        source: "feed.example.org".into(),
        release: "[Group] Frieren - 02 (1080p)".into(),
        fitted_by: "subtitles".into(),
        pieces: vec![crate::styled_subtitles::Piece {
            from: 0.0,
            offset: 2.5,
        }],
        lines: 300,
        matched: 280,
        fonts: Vec::new(),
        fetched_at: 5,
    };
    crate::styled_subtitles::keep(
        &world.pool,
        &world.tools.subtitles,
        &kept,
        "[Script Info]\n",
        &[],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn fetched_subtitles_are_listed_and_removed_by_admins_only() {
    let world = world().await;
    let (admin, viewer) = (
        token(&world.pool, "admin", true).await,
        token(&world.pool, "viewer", false).await,
    );
    let app = app(&world);
    let (status, body) = call(&app, &admin, "GET", "/api/v1/series/1/styled-subtitles").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["feed"], &body["fetched"]),
        (&json!(false), &json!([]))
    );
    kept(&world).await;
    for (method, uri) in [
        ("GET", "/api/v1/series/1/styled-subtitles"),
        ("DELETE", "/api/v1/files/2/styled-subtitles"),
    ] {
        assert_eq!(
            call(&app, &viewer, method, uri).await.0,
            StatusCode::FORBIDDEN,
            "{uri}"
        );
    }
    let (_, body) = call(&app, &admin, "GET", "/api/v1/series/1/styled-subtitles").await;
    let track = crate::styled_subtitles::track_id("en");
    assert_eq!(
        body["fetched"],
        json!([{"file_id": 2, "season": 1, "episode": 2, "track": track, "language": "en",
                "from": "feed.example.org", "release": "[Group] Frieren - 02 (1080p)",
                "fitted_by": "subtitles", "shifts": [{"from": 0.0, "seconds": 2.5}],
                "lines": 300, "matched": 280, "fonts": 0, "fetched_at": 5}])
    );
    assert_eq!(
        call(&app, &admin, "DELETE", "/api/v1/files/2/styled-subtitles")
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, &admin, "DELETE", "/api/v1/files/2/styled-subtitles")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, body) = call(&app, &admin, "GET", "/api/v1/series/1/styled-subtitles").await;
    assert_eq!(body["fetched"], json!([]));
}
