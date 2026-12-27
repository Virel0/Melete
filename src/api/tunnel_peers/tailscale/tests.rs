use super::*;
use crate::ways_in::{guard, parse_nets, parse_ways};
use axum::body::Body;
use axum::extract::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

#[test]
fn reserves_service_addresses_and_rejects_mapped_ips() {
    for denied in [
        "127.0.0.1",
        "100.63.255.255",
        "100.128.0.0",
        "100.100.0.25",
        "100.100.100.100",
        "100.115.93.9",
        "100.101.102.103",
        "::ffff:100.74.1.2",
        "fd7a:115c:a1e0::53",
        "::1",
    ] {
        assert!(!device_ip(denied.parse().unwrap()));
    }
}

#[test]
fn a_rule_for_one_device_reuses_the_way_parser_and_never_grants_admin() {
    let ask = Check {
        server: "fd7a:115c:a1e0::1".into(),
        device: None,
        this_device: true,
        port: 8100,
        access: Access::Both,
        video_mbps: 8,
        local_status: false,
    };
    let device = "fd7a:115c:a1e0::2".parse().unwrap();
    let Ok(answer) = evaluate(
        &WaysIn::default(),
        device,
        Connection::TailnetRange,
        ask.server.parse().unwrap(),
        device,
        ask,
    ) else {
        panic!("valid addresses should yield a rule");
    };
    assert_eq!(answer["server"], "[fd7a:115c:a1e0::1]:8100");
    assert_eq!(answer["unrestricted"], true);
    let rules = WaysIn {
        ways: Some(parse_ways(answer["rule"].as_str().unwrap()).unwrap()),
        proxies: vec![],
    };
    assert_eq!(rules.video_limit(device).0, Some(8_000_000));
    assert!(rules.allows(device, Part::Video).is_ok());
    assert!(rules.allows(device, Part::Admin).is_err());
    assert!(
        rules
            .allows("fd7a:115c:a1e0::3".parse().unwrap(), Part::Music)
            .is_err()
    );
}

#[tokio::test]
async fn only_admins_can_preview_and_forwarded_addresses_cannot_prove_a_route() {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "operator", true).await;
    let (_, token) =
        crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "device")
            .await
            .unwrap();
    let ways = Arc::new(WaysIn {
        ways: Some(
            parse_ways(
                "tailscale-1 100.84.7.2 music; home 100.84.7.2 video max=8M; proxy 10.0.0.8 all",
            )
            .unwrap(),
        ),
        proxies: parse_nets("10.0.0.8,100.84.7.4").unwrap(),
    });
    let app = super::super::routes(pool, Arc::default())
        .layer(middleware::from_fn_with_state(ways.clone(), guard));
    let send = async |device: &str, login: bool, server: &str| {
        let mut request = Request::builder()
            .uri("/api/v1/tunnel/tailscale")
            .method("POST")
            .extension(ConnectInfo("10.0.0.8:5322".parse::<SocketAddr>().unwrap()))
            .header("x-forwarded-for", "100.84.7.2")
            .header("content-type", "application/json");
        if login {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let body =
            json!({"server":server,"device":device,"port":8100,"access":"video","video_mbps":9});
        let response = app
            .clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let code = response.status();
        if code == StatusCode::OK {
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "private, no-store"
            );
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice::<Value>(&bytes).unwrap())
    };
    assert_eq!(
        send("100.84.7.2", true, "auto").await.0,
        StatusCode::BAD_REQUEST
    );
    let call = async |device: &str, login: bool| send(device, login, "100.84.7.1").await;
    assert_eq!(call("100.84.7.2", false).await.0, StatusCode::UNAUTHORIZED);
    let (code, answer) = call("100.84.7.2", true).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(answer["current_parts"], json!(["music"]));
    assert_eq!(answer["same_peer"], false);
    assert_eq!(answer["connection"], "proxy");
    assert_eq!(answer["local_status"], Value::Null);
    assert_eq!(answer["rule"], "tailscale-2 100.84.7.2 video max=9M");
    assert!(
        ways.allows("100.84.7.2".parse().unwrap(), Part::Video)
            .is_err()
    );
    assert_eq!(call("100.84.7.4", true).await.1["rule"], Value::Null);
    let (code, error) = call("https://invalid.example/token", true).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert!(!error.to_string().contains("token"));
}

#[test]
fn requested_verification_requires_a_positive_match_to_suggest_a_rule() {
    let output = json!({"rule":"candidate"});
    for status in [
        "disabled",
        "unavailable",
        "running_mismatch",
        "starting",
        "busy",
    ] {
        let checked = with_status(output.clone(), Some(status));
        assert_eq!(checked["rule"], Value::Null);
        assert_eq!(checked["local_status"], status);
    }
    for status in [Some("running_match"), None] {
        let checked = with_status(output.clone(), status);
        assert_eq!(checked["rule"], "candidate");
        assert_eq!(
            with_status(json!({"rule":null}), status)["rule"],
            Value::Null
        );
    }
}

#[tokio::test]
async fn a_signed_in_non_admin_cannot_request_local_status() {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "viewer", false).await;
    let (_, token) =
        crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "device")
            .await
            .unwrap();
    let app = super::super::routes(pool, Arc::default());
    let body = json!({"server":"auto","this_device":true,"port":8100,
        "access":"music","video_mbps":0,"local_status":true});
    let request = Request::builder()
        .uri("/api/v1/tunnel/tailscale")
        .method("POST")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn current_device_never_guesses_from_a_proxy_or_forwarded_identity() {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "operator", true).await;
    let (_, token) =
        crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "device")
            .await
            .unwrap();
    let ways = Arc::new(WaysIn {
        ways: None,
        proxies: parse_nets("100.84.7.4").unwrap(),
    });
    let app = super::super::routes(pool, Arc::default())
        .layer(middleware::from_fn_with_state(ways, guard));
    let send = async |peer: &str, header_name: &str, body: &Value| {
        let mut req = Request::builder()
            .uri("/api/v1/tunnel/tailscale")
            .method("POST")
            .extension(ConnectInfo(SocketAddr::new(peer.parse().unwrap(), 5322)))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json");
        if header_name == "transport" {
            req = req.extension(crate::ways_in::ProxiedClient(
                "100.84.7.99".parse().unwrap(),
            ));
        } else if !header_name.is_empty() {
            req = req.header(header_name, "100.84.7.99");
        }
        let response = app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let code = response.status();
        if code == StatusCode::OK {
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "private, no-store"
            );
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!result.to_string().contains("100.84.7.99"));
        (code, result)
    };
    let ask = json!({"server":"100.84.7.1","this_device":true,"port":8100,"access":"music","video_mbps":0});
    let device = "100.84.7.2";
    for peer in [device, "::ffff:100.84.7.2"] {
        let (code, result) = send(peer, "", &ask).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(result["rule"], "tailscale-1 100.84.7.2 music");
        assert_eq!(result["same_peer"], true);
        assert_eq!(result["connection"], "tailnet_range");
    }
    for peer in [
        "127.0.0.1",
        "::1",
        "172.17.0.1",
        "100.84.7.4",
        "100.100.100.100",
    ] {
        let (code, result) = send(peer, "", &ask).await;
        assert_eq!(code, StatusCode::CONFLICT);
        assert!(!result.to_string().contains(peer));
    }
    let mut manual = ask.clone();
    manual["device"] = json!(device);
    assert_eq!(send(device, "", &manual).await.0, StatusCode::BAD_REQUEST);
    manual.as_object_mut().unwrap().remove("this_device");
    for header in [
        "transport",
        "x-forwarded-for",
        "x-forwarded-proto",
        "forwarded",
        "via",
        "x-real-ip",
        "tailscale-user-login",
    ] {
        assert_eq!(send(device, header, &ask).await.0, StatusCode::CONFLICT);
        let (code, result) = send(device, header, &manual).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(result["connection"], "forwarded");
        assert_eq!(result["rule"], Value::Null);
    }
    let (_, result) = send("127.0.0.1", "", &manual).await;
    assert_eq!(result["connection"], "loopback");
    assert_eq!(result["same_peer"], false);
}
