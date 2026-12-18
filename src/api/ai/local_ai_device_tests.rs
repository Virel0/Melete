//! What the apps may keep on a device, with a tiny encoder and an untrained head standing in
//! for Melete's: the routes are checked against those files themselves.

use axum::body::Body;
use axum::http::{Request, Response, header};
use burn::tensor::Device;
use helicon_models::MixRules;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::local_ai::catalogue::Model;
use crate::local_ai::mix::{self, Mixer};
use crate::local_ai::on_device::SETTING;
use crate::local_ai::testing::{folder, model_of, tiny, turn_on};

const HEAD: &str = "test-head-1.bpk";

struct Setup {
    pool: SqlitePool,
    app: Router,
    token: String,
    encoder: Model,
    head: Model,
    dir: tempfile::TempDir,
}

/// The local AI on with a tiny encoder and head, answering mixes; devices may keep the models
/// when `on_device`.
async fn setup(on_device: bool) -> Setup {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "alice", false).await;
    let kind = crate::auth::TokenKind::Session;
    let token = crate::auth::issue_token(&pool, user.id, kind, "t")
        .await
        .unwrap()
        .1;
    turn_on(&pool).await;
    if on_device {
        set(&pool, SETTING, "on").await;
    }
    let (dir, encoder) = folder();
    let path = dir.path().join(HEAD);
    MixRules::init(tiny().hidden_size, &Device::flex())
        .save(&path)
        .unwrap();
    let head = Model {
        id: "test-head-1",
        ..model_of(&[(HEAD, &std::fs::read(path).unwrap())])
    };
    let local = Local {
        search: Arc::new(Searcher::with(encoder, tiny)),
        mixer: Arc::new(Mixer::with(head)),
        sound: Arc::default(),
    };
    let app = routes_with(
        pool.clone(),
        None,
        Arc::default(),
        (local, dir.path().to_path_buf()),
    );
    Setup {
        pool,
        app,
        token,
        encoder,
        head,
        dir,
    }
}

async fn set(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(name)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

/// A GET with `headers`, its answer whole.
async fn get(s: &Setup, uri: &str, headers: &[(header::HeaderName, &str)]) -> Response<Body> {
    let mut request =
        Request::get(uri).header(header::AUTHORIZATION, format!("Bearer {}", s.token));
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    s.app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn json_of(response: Response<Body>) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn bytes_of(response: Response<Body>) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

#[tokio::test]
async fn while_it_is_off_both_routes_refuse_and_no_feature_is_offered() {
    let s = setup(false).await;
    let (status, body) = json_of(get(&s, "/api/v1/ai/device", &[]).await).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let uri = format!("/api/v1/ai/device/files/{HEAD}");
    assert_eq!(get(&s, &uri, &[]).await.status(), StatusCode::FORBIDDEN);
    let (_, about) = json_of(get(&s, "/api/v1/ai", &[]).await).await;
    for (key, feature) in about["features"].as_object().unwrap() {
        assert_eq!(feature["device"], false, "{key}");
    }
    assert_eq!(about["features"]["mixes"]["engine"], "local");
}

#[tokio::test]
async fn a_device_may_keep_the_music_models_with_their_sizes_and_checksums() {
    let s = setup(true).await;
    let (status, body) = json_of(get(&s, "/api/v1/ai/device", &[]).await).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["on"], true);
    assert_eq!(body["keep_days"], 30);
    assert_eq!(body["packs"], json!([]));
    assert_eq!(
        body["features"],
        json!([{ "feature": "mixes", "models": ["test-model-1", "test-head-1"], "packs": [] },
               { "feature": "music_search", "models": ["test-model-1", "test-head-1"], "packs": [] }])
    );
    let models = body["models"].as_array().unwrap();
    assert_eq!(models.len(), 2);
    let head = &s.head.files[0];
    assert_eq!(
        models[1]["files"],
        json!([{ "name": HEAD, "bytes": head.bytes, "sha256": head.sha256,
                 "url": format!("/api/v1/ai/device/files/{HEAD}") }])
    );
    assert_eq!(
        models[0]["files"].as_array().unwrap().len(),
        s.encoder.files.len()
    );
    assert!(body["version"].as_str().is_some_and(|v| v.len() == 16));

    let (_, about) = json_of(get(&s, "/api/v1/ai", &[]).await).await;
    let features = &about["features"];
    assert_eq!(features["mixes"]["device"], true);
    assert_eq!(features["music_search"]["device"], true);
    assert_eq!(features["search"]["device"], false);

    // Mixes handed to OpenRouter: nothing for a device to answer.
    set(&s.pool, mix::MIX_SETTING, "openrouter").await;
    let (status, body) = json_of(get(&s, "/api/v1/ai/device", &[]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["features"], &body["models"]),
        (&json!([]), &json!([]))
    );
    let uri = format!("/api/v1/ai/device/files/{HEAD}");
    assert_eq!(get(&s, &uri, &[]).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_file_is_served_whole_or_in_part_and_only_while_it_is_the_catalogues() {
    let s = setup(true).await;
    let kept = std::fs::read(s.dir.path().join(HEAD)).unwrap();
    let uri = format!("/api/v1/ai/device/files/{HEAD}");
    let etag = format!("\"{}\"", s.head.files[0].sha256);

    let whole = get(&s, &uri, &[]).await;
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.headers()[header::ETAG], etag.as_str());
    assert!(
        whole.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .starts_with("private")
    );
    assert_eq!(bytes_of(whole).await, kept);

    // Resumed: the rest from where it stopped, while the ETag still names the file.
    let part = get(
        &s,
        &uri,
        &[(header::RANGE, "bytes=10-"), (header::IF_RANGE, &etag)],
    )
    .await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes_of(part).await, kept[10..]);
    let stale = get(
        &s,
        &uri,
        &[
            (header::RANGE, "bytes=10-"),
            (header::IF_RANGE, "\"other\""),
        ],
    )
    .await;
    assert_eq!(stale.status(), StatusCode::OK);
    assert_eq!(bytes_of(stale).await, kept);

    // Only the names offered, never a path or another model of the catalogue.
    for name in [
        "test-other.bpk",
        "..%2Ftest-head-1.bpk",
        "speech-to-text-1.bin",
    ] {
        let uri = format!("/api/v1/ai/device/files/{name}");
        assert_eq!(
            get(&s, &uri, &[]).await.status(),
            StatusCode::NOT_FOUND,
            "{name}"
        );
    }
    let tokenizer = format!("/api/v1/ai/device/files/{}", s.encoder.files[1].name);
    assert_eq!(get(&s, &tokenizer, &[]).await.status(), StatusCode::OK);

    // Changed on disk: no longer the catalogue's, so not served.
    let mut changed = kept.clone();
    changed[0] ^= 0xff;
    std::fs::write(s.dir.path().join(HEAD), &changed).unwrap();
    assert_eq!(get(&s, &uri, &[]).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_person_downloads_two_files_at_once() {
    let s = setup(true).await;
    let uri = format!("/api/v1/ai/device/files/{HEAD}");
    let first = get(&s, &uri, &[]).await;
    let second = get(&s, &uri, &[]).await;
    assert_eq!(
        (first.status(), second.status()),
        (StatusCode::OK, StatusCode::OK)
    );
    let (status, body) = json_of(get(&s, &uri, &[]).await).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    // One finished: another may start.
    bytes_of(first).await;
    assert_eq!(get(&s, &uri, &[]).await.status(), StatusCode::OK);
    drop(second);
}
