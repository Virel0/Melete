//! Tests of devices that name who is signing in, through the routes and the event stream.

use super::*;
use crate::ways_in::WaysIn;

const START: &str = "/api/v1/auth/quick-connect";

/// The routes with every request coming from `address`, as the guard notes it.
fn from(app: &Router, address: &str) -> Router {
    let ways = Arc::new(WaysIn::default());
    let address: SocketAddr = format!("{address}:5000").parse().unwrap();
    app.clone()
        .layer(middleware::from_fn_with_state(ways, crate::ways_in::guard))
        .layer(Extension(ConnectInfo(address)))
}

async fn start_as(app: &Router, username: &str) -> (Vec<String>, String) {
    let body = json!({ "device_name": "Phone", "username": username });
    let (status, _, text) = send(app, START, &[], body).await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let started: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
    let code = started["code"].as_str().unwrap().to_owned();
    (started.keys().cloned().collect(), code)
}

async fn waiting(app: &Router, authorization: &str) -> (StatusCode, Value) {
    let request = Request::get(format!("{START}/waiting"))
        .header(header::AUTHORIZATION, authorization)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn a_device_at_home_is_shown_to_whom_it_names_and_let_in_or_turned_away() {
    let (pool, app, _, password) = setup().await;
    let viewer = bearer(&app, "viewer", &password).await;
    let home = from(&app, "192.168.1.20");
    let (_, code) = start_as(&home, " Viewer ").await;
    let (status, list) = waiting(&app, &viewer).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list[0]["code"], code.as_str());
    assert_eq!(list[0]["address"], "192.168.1.20");
    let auth = [("authorization", viewer.as_str())];
    let approve = format!("{START}/approve");
    let body = json!({ "code": code });
    assert_eq!(send(&app, &approve, &auth, body).await.0, StatusCode::OK);
    assert_eq!(waiting(&app, &viewer).await.1, json!([]));

    let (_, code) = start_as(&home, "viewer").await;
    let refuse = format!("{START}/refuse");
    let body = json!({ "code": code });
    let (status, _, said) = send(&app, &refuse, &auth, body.clone()).await;
    assert_eq!(
        (status, said.as_str()),
        (StatusCode::OK, r#"{"device_name":"Phone"}"#)
    );
    assert_eq!(
        send(&app, &refuse, &auth, body).await.0,
        StatusCode::NOT_FOUND
    );
    start_as(&home, "viewer").await;
    assert_eq!(waiting(&app, &viewer).await.1, json!([]), "refused lately");

    // A key that only reads is told nothing: a code is as good as a sign-in to whoever has it.
    let id = auth::find_user(&pool, "viewer").await.unwrap().unwrap().id;
    let key = auth::issue_scoped(&pool, id, TokenKind::ApiKey, "reader", Scope::Read)
        .await
        .unwrap()
        .1;
    let (status, _) = waiting(&app, &format!("Bearer {key}")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_answer_never_says_who_there_is() {
    let (_, app, _, password) = setup().await;
    let viewer = bearer(&app, "viewer", &password).await;
    let outside = from(&app, "203.0.113.9");
    let (known, _) = start_as(&outside, "viewer").await;
    let (unknown, _) = start_as(&outside, "nobody").await;
    let (home, _) = start_as(&from(&app, "192.168.1.21"), "nobody").await;
    assert_eq!(known, unknown);
    assert_eq!(known, home);
    assert_eq!(
        waiting(&app, &viewer).await.1,
        json!([]),
        "asked from outside"
    );
}
