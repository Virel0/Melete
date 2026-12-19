//! A reading key reaches the reading routes (those documented as taking one) and nothing else:
//! every other route refuses it, given as HTTP Basic, as KOReader's headers, or as a bearer token.

use std::collections::BTreeSet;

use axum::http::{Method, StatusCode};
use base64::Engine;

use super::access::{concrete, public, spec, sweep};
use super::openapi::full_server;
use super::*;

/// The operations documented as taking a reading key, with HEAD beside each GET.
fn reading_operations() -> BTreeSet<(Method, String)> {
    let spec = spec();
    let mut found = BTreeSet::new();
    for (path, operations) in spec["paths"].as_object().unwrap() {
        for (method, operation) in operations.as_object().unwrap() {
            let takes_key = operation["security"]
                .as_array()
                .is_some_and(|ways| ways.iter().any(|way| way.get("readingKey").is_some()));
            let Ok(method) = method.to_ascii_uppercase().parse::<Method>() else {
                continue;
            };
            if takes_key {
                if method == Method::GET {
                    found.insert((Method::HEAD, path.clone()));
                }
                found.insert((method, path.clone()));
            }
        }
    }
    found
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
    let reading = reading_operations();
    assert!(
        !reading.is_empty(),
        "no route is documented as taking a reading key"
    );
    let (routes, _) = sweep(&app).await;
    let (mut reached, mut wrong) = (BTreeSet::new(), Vec::new());
    for (method, path) in routes.keys() {
        if public(method, path).is_some() {
            continue;
        }
        for (n, way) in ways.iter().enumerate() {
            let status = answer(&app, method, path, way).await;
            let refused = [StatusCode::UNAUTHORIZED, StatusCode::METHOD_NOT_ALLOWED];
            // The reading routes take the key as Basic or KOReader's headers, never as a token.
            let operation = (method.clone(), path.clone());
            if reading.contains(&operation) && n < 2 {
                // Past the key: answered, its missing body or bad document refused, or nothing
                // there to see.
                let past = [
                    StatusCode::OK,
                    StatusCode::BAD_REQUEST,
                    StatusCode::NOT_FOUND,
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                ];
                if past.contains(&status) {
                    reached.insert((operation, n));
                } else {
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
    // Every documented reading route, each both ways.
    let expected: BTreeSet<_> = reading
        .iter()
        .flat_map(|operation| [(operation.clone(), 0), (operation.clone(), 1)])
        .collect();
    assert_eq!(reached, expected);
}
