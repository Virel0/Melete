use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use base64::Engine;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, key_md5, testing};

/// alice, with a reading key, and the routes.
struct Fixture {
    pool: SqlitePool,
    app: Router,
    key: String,
    password: String,
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let (alice, password) = testing::user_with_password(&pool, "alice", false).await;
    let (_, key) = auth::make_reading_key(&pool, alice.id, "Kobo")
        .await
        .unwrap();
    Fixture {
        app: routes(pool.clone(), Arc::default()),
        pool,
        key,
        password,
    }
}

/// Signed in as KOReader does: the user name and the MD5 of what was typed as the password.
fn koreader(user: &str, typed: &str) -> Vec<(&'static str, String)> {
    vec![
        ("x-auth-user", user.to_owned()),
        ("x-auth-key", key_md5(typed)),
    ]
}

/// Signed in as an OPDS reader does: HTTP Basic.
fn basic(user: &str, typed: &str) -> Vec<(&'static str, String)> {
    let pair = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{typed}"));
    vec![("authorization", format!("Basic {pair}"))]
}

const AUTH: &str = "/api/v1/koreader/users/auth";

async fn send(app: &Router, signed: &[(&'static str, String)]) -> (StatusCode, Value) {
    let mut request = Request::builder().uri(AUTH);
    for (name, value) in signed {
        request = request.header(*name, value);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_reading_key_signs_koreader_in_and_the_password_never_does() {
    let f = fixture().await;
    let (status, body) = send(&f.app, &koreader("alice", &f.key)).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "authorized": "OK" }))
    );
    assert_eq!(
        send(&f.app, &basic("Alice", &f.key)).await.0,
        StatusCode::OK
    );
    // The account's password, over Basic or as KOReader sends it, is refused.
    for signed in [basic("alice", &f.password), koreader("alice", &f.password)] {
        assert_eq!(send(&f.app, &signed).await.0, StatusCode::UNAUTHORIZED);
    }
    // Nothing at all asks for Basic.
    let request = Request::builder().uri(AUTH).body(Body::empty()).unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(
        response.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .starts_with("Basic ")
    );
}

#[tokio::test]
async fn a_revoked_key_is_refused() {
    let f = fixture().await;
    let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let id = auth::reading_keys(&f.pool, alice).await.unwrap()[0].id;
    assert!(auth::revoke_reading_key(&f.pool, alice, id).await.unwrap());
    let (status, _) = send(&f.app, &koreader("alice", &f.key)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_keys_are_slowed_down_as_sign_ins_are() {
    let f = fixture().await;
    for _ in 0..5 {
        let (status, _) = send(&f.app, &basic("alice", "not the key")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Locked now, the right key too, until the window passes.
    let (status, _) = send(&f.app, &basic("alice", &f.key)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
