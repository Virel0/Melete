use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::db;

async fn ask(app: Router, token: &str) -> (StatusCode, Value) {
    let response = app
        .oneshot(
            Request::get("/api/v1/admin/local-ai")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn token(pool: &SqlitePool, name: &str, admin: bool) -> String {
    let user = crate::auth::testing::user(pool, name, admin).await;
    auth::issue_token(pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

#[tokio::test]
async fn admins_see_each_model_and_its_files_and_others_are_refused() {
    let pool = db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    // Another version of the weights: the wrong size.
    std::fs::write(dir.path().join("text-encoder-1.bpk"), b"older weights").unwrap();
    let app = routes(pool.clone(), dir.path().to_path_buf());

    let (status, body) = ask(app.clone(), &token(&pool, "alice", true).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["built"], cfg!(feature = "local-ai"));
    assert_eq!(body["on"], false);
    assert!(body["threads"].as_u64().unwrap() >= 1);
    assert_eq!(body["titles"]["titles"], 0);
    assert_eq!(body["titles"]["embedded"], 0);
    let model = &body["models"][0];
    assert_eq!(model["id"], "text-encoder-1");
    assert_eq!(model["tier"], 1);
    assert_eq!(model["licence"], "Apache-2.0");
    assert_eq!(model["state"], "wrong_size");
    let files: Vec<(&str, &str)> = model["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap(), f["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        files,
        [
            ("text-encoder-1.bpk", "wrong_size"),
            ("text-encoder-1-tokenizer.json", "missing"),
            ("text-encoder-1-licence.txt", "missing"),
        ]
    );
    assert_eq!(model["files"][0]["bytes"], 213_700_352);

    let (status, _) = ask(app, &token(&pool, "bob", false).await).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_setting_turns_it_on_and_limits_its_cores() {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
             ('MELETE_LOCAL_AI_THREADS', '1', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = routes(pool.clone(), dir.path().to_path_buf());
    let (status, body) = ask(app, &token(&pool, "alice", true).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["on"], true);
    assert_eq!(body["threads"], 1);
    assert_eq!(body["models"][0]["state"], "missing");
}

#[tokio::test]
async fn each_model_says_how_long_it_took_here() {
    let pool = db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let took = std::time::Duration::from_millis(640);
    let title = crate::local_ai::timings::Task::Title;
    crate::local_ai::timings::note(&pool, "text-encoder-1", title, 32, took)
        .await
        .unwrap();
    let app = routes(pool.clone(), dir.path().to_path_buf());
    let (status, body) = ask(app, &token(&pool, "alice", true).await).await;
    assert_eq!(status, StatusCode::OK);
    let timings = body["models"][0]["timings"].as_array().unwrap();
    assert_eq!(timings.len(), 1);
    assert_eq!(timings[0]["task"], "title");
    assert_eq!(timings[0]["items"], 32);
    assert_eq!(timings[0]["millis"], 640);
    assert!(timings[0]["measured_at"].as_i64().unwrap() > 0);
    assert!(timings[0].get("model").is_none());
}
