use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::db;
use crate::local_ai::download;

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

/// A fake release that has no files, logging every path asked for.
async fn empty_release() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let log: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let router = Router::new().fallback(move |uri: axum::http::Uri| {
        let seen = seen.clone();
        async move {
            seen.lock().unwrap().push(uri.path().to_owned());
            StatusCode::NOT_FOUND
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v0.1.0", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, log)
}

/// The local AI's routes, downloading from a fake release into a fresh data folder.
async fn downloading(
    pool: &SqlitePool,
) -> (
    Router,
    Arc<std::sync::Mutex<Vec<String>>>,
    tempfile::TempDir,
) {
    let (base, log) = empty_release().await;
    let data = tempfile::tempdir().unwrap();
    let source = crate::local_ai::download::Source::local(base);
    let downloads = Arc::new(queue::Downloads::with_source(source));
    let app = routes_with(pool.clone(), data.path().join("models"), downloads);
    (app, log, data)
}

async fn post(app: Router, path: &str, token: &str) -> (StatusCode, Value) {
    let response = app
        .oneshot(
            Request::post(path)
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

async fn turn_on(pool: &SqlitePool, name: &str) {
    sqlx::query("INSERT OR REPLACE INTO settings (name, value, updated_at) VALUES (?, 'on', 0)")
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
}

const ONE: &str = "/api/v1/admin/local-ai/models/text-encoder-1/download";
const NEEDED: &str = "/api/v1/admin/local-ai/download";

#[tokio::test]
async fn only_an_admin_may_start_a_download() {
    let pool = db::open_in_memory().await;
    turn_on(&pool, download::SETTING).await;
    turn_on(&pool, "MELETE_LOCAL_AI").await;
    let (app, log, _data) = downloading(&pool).await;
    let bob = token(&pool, "bob", false).await;
    for path in [ONE, NEEDED] {
        let (status, _) = post(app.clone(), path, &bob).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nothing_is_downloaded_while_downloading_is_off() {
    let pool = db::open_in_memory().await;
    turn_on(&pool, "MELETE_LOCAL_AI").await;
    let (app, log, data) = downloading(&pool).await;
    let alice = token(&pool, "alice", true).await;
    for path in [ONE, NEEDED] {
        let (status, body) = post(app.clone(), path, &alice).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}");
        assert_eq!(body["reason"], "download_off");
    }
    let (_, body) = ask(app, &alice).await;
    assert_eq!(body["download"]["on"], false);
    assert_eq!(body["download"]["release"], "0.1.0");
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(log.lock().unwrap().is_empty());
    assert!(!data.path().join("models").exists());
}

#[tokio::test]
async fn only_the_catalogues_models_can_be_downloaded() {
    let pool = db::open_in_memory().await;
    turn_on(&pool, download::SETTING).await;
    let (app, log, _data) = downloading(&pool).await;
    let alice = token(&pool, "alice", true).await;
    for id in [
        "nope-1",
        "..%2F..%2Fetc%2Fpasswd",
        "text-encoder-1.bpk",
        "%2E%2E",
    ] {
        let path = format!("/api/v1/admin/local-ai/models/{id}/download");
        let (status, _) = post(app.clone(), &path, &alice).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}");
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(log.lock().unwrap().is_empty());
}

/// Without the local AI in the build, nothing is downloaded, and the answer says why.
#[cfg(not(feature = "local-ai"))]
#[tokio::test]
async fn a_build_without_the_local_ai_downloads_nothing() {
    let pool = db::open_in_memory().await;
    turn_on(&pool, download::SETTING).await;
    turn_on(&pool, "MELETE_LOCAL_AI").await;
    let (app, log, _data) = downloading(&pool).await;
    let alice = token(&pool, "alice", true).await;
    for path in [ONE, NEEDED] {
        let (status, body) = post(app.clone(), path, &alice).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}");
        assert_eq!(body["reason"], "not_built");
        assert!(body["error"].as_str().unwrap().contains("-ai"));
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(log.lock().unwrap().is_empty());
}

/// An admin's Download asks Helicon's release for each of the model's files, one after
/// another, by the catalogue's names, and the page says how it went.
#[cfg(feature = "local-ai")]
#[tokio::test]
async fn an_admin_downloads_a_models_files_from_the_release() {
    let pool = db::open_in_memory().await;
    turn_on(&pool, download::SETTING).await;
    let (app, log, _data) = downloading(&pool).await;
    let alice = token(&pool, "alice", true).await;
    let (status, body) = post(app.clone(), NEEDED, &alice).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "nothing_needed");
    let (status, body) = post(app.clone(), ONE, &alice).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["added"], 3);
    let mut failed = 0;
    for _ in 0..500 {
        let (_, body) = ask(app.clone(), &alice).await;
        failed = body["download"]["failed"].as_array().unwrap().len();
        if failed == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(failed, 3, "the fake release has none of them");
    assert_eq!(
        *log.lock().unwrap(),
        [
            "/v0.1.0/text-encoder-1.bpk",
            "/v0.1.0/text-encoder-1-tokenizer.json",
            "/v0.1.0/text-encoder-1-licence.txt",
        ]
    );
}

/// Admins see which engine answers each AI feature; OpenRouter as its settings set it up, with
/// what it's sent; others are refused.
#[tokio::test]
async fn admins_see_which_engine_answers_each_ai_feature() {
    let pool = db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let app = routes(pool.clone(), dir.path().to_path_buf());
    let get = |token: String| {
        let app = app.clone();
        async move {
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
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let admin = token(&pool, "alice", true).await;
    let (status, body) = get(admin.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let engines = |body: &Value| -> Vec<(String, String)> {
        body["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["key"].as_str().unwrap().to_owned(),
                    f["engine"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    assert!(engines(&body).iter().all(|(_, e)| e == "off"), "{body}");
    let features = &body["features"];
    assert_eq!(
        features[0]["name"],
        "Finding movies and series by description"
    );

    let none = |_: &str| None;
    let values = [("MELETE_OPENROUTER_KEY".to_owned(), Some("k".to_owned()))];
    crate::settings::save(&pool, "openrouter", &values.into_iter().collect(), &none)
        .await
        .unwrap()
        .unwrap();
    let (_, body) = get(admin.clone()).await;
    let features = &body["features"];
    assert_eq!(features[0]["engine"], "openrouter");
    assert!(
        features[0]["sends"]
            .as_str()
            .unwrap()
            .contains("OpenRouter")
    );
    assert_eq!(features[3]["key"], "picks");
    assert_eq!(features[3]["engine"], "off", "AI picks are off");

    // Turned off, with the key kept: off in the table too.
    let values = [("MELETE_OPENROUTER".to_owned(), Some("off".to_owned()))];
    crate::settings::save(&pool, "openrouter", &values.into_iter().collect(), &none)
        .await
        .unwrap()
        .unwrap();
    let (_, body) = get(admin.clone()).await;
    assert!(engines(&body).iter().all(|(_, e)| e == "off"), "{body}");

    let (status, _) = get(token(&pool, "bob", false).await).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
