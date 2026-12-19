//! A reading key reaches the reading routes (KOReader's) and nothing else: every other route refuses it, given
//! as HTTP Basic, as KOReader's headers, or as a bearer token.

use axum::http::{Method, StatusCode};
use base64::Engine;

use super::access::{concrete, public, sweep};
use super::openapi::full_server;
use super::*;

/// The routes a reading key is for.
fn reading_route(path: &str) -> bool {
    path.starts_with("/api/v1/koreader/")
}

async fn answer(
    app: &Router,
    method: &Method,
    path: &str,
    headers: &[(&str, String)],
) -> StatusCode {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(concrete(path));
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let request = request.body(Body::empty()).unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

#[tokio::test]
async fn a_reading_key_reaches_no_other_route() {
    let (pool, app, _artwork) = full_server().await;
    let alice = crate::auth::testing::user(&pool, "alice", true).await;
    let (_, key) = crate::auth::make_reading_key(&pool, alice.id, "Kobo")
        .await
        .unwrap();
    let pair = base64::engine::general_purpose::STANDARD.encode(format!("alice:{key}"));
    let ways: [Vec<(&str, String)>; 3] = [
        vec![("authorization", format!("Basic {pair}"))],
        vec![
            ("x-auth-user", "alice".to_owned()),
            ("x-auth-key", crate::auth::key_md5(&key)),
        ],
        vec![("authorization", format!("Bearer {key}"))],
    ];
    let (routes, _) = sweep(&app).await;
    let (mut reached, mut wrong) = (0, Vec::new());
    for (method, path) in routes.keys() {
        if public(method, path).is_some() {
            continue;
        }
        for (n, way) in ways.iter().enumerate() {
            let status = answer(&app, method, path, way).await;
            let refused = [StatusCode::UNAUTHORIZED, StatusCode::METHOD_NOT_ALLOWED];
            // KOReader's routes take the key as Basic or KOReader's headers, never as a token.
            if reading_route(path) && n < 2 {
                // Past the key: answered, or its missing body or bad document refused.
                let past = [
                    StatusCode::OK,
                    StatusCode::BAD_REQUEST,
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                ];
                if past.contains(&status) {
                    reached += 1;
                } else if status != StatusCode::METHOD_NOT_ALLOWED {
                    wrong.push(format!("{method} {path} refused a reading key: {status}"));
                }
            } else if !refused.contains(&status) {
                wrong.push(format!(
                    "{method} {path} answered {status} to a reading key"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Its three routes, and HEAD on the two that GET, each both ways.
    assert_eq!(reached, 10);
}
