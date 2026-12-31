//! `GET /api/v1/admin/outgoing` and `/api/v1/admin/outgoing/hours` (admins only): what Melete
//! sent outside itself, from what's noted in memory as it leaves ([`crate::outgoing`]).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;

use super::auth::{AppState, require_admin};
use super::{ApiError, bad_request};
use crate::outgoing::{self, Purpose};

/// When this server started counting.
#[derive(Clone, Copy)]
struct Since(i64);

pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool,
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/outgoing", get(latest))
        .route("/api/v1/admin/outgoing/hours", get(hours))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(Since(crate::db::unix_now()))
}

/// Never kept by a browser: it says what people searched for.
fn unkept(body: serde_json::Value) -> Response {
    let mut answer = Json(body).into_response();
    answer
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    purpose: Option<String>,
    before: Option<u64>,
    limit: Option<usize>,
}

/// The latest requests, newest first.
async fn latest(Query(which): Query<Which>) -> Result<Response, ApiError> {
    let limit = which.limit.unwrap_or(100);
    if !(1..=500).contains(&limit) {
        return Err(bad_request("limit takes 1 to 500"));
    }
    if let Some(asked) = &which.purpose
        && Purpose::all().all(|purpose| purpose.key() != asked)
    {
        return Err(bad_request("no such purpose"));
    }
    let requests = outgoing::log().latest(which.purpose.as_deref(), which.before, limit);
    Ok(unkept(json!({ "requests": requests })))
}

/// How many requests each hour had for each purpose, over the last week.
async fn hours(State(since): State<Since>) -> Response {
    let mut hours: Vec<serde_json::Value> = Vec::new();
    for (at, purpose, count) in outgoing::log().hours() {
        let mut one = json!(count);
        one["purpose"] = purpose.key().into();
        match hours.last_mut() {
            Some(hour) if hour["at"] == at => {
                if let Some(purposes) = hour["purposes"].as_array_mut() {
                    purposes.push(one);
                }
            }
            _ => hours.push(json!({ "at": at, "purposes": [one] })),
        }
    }
    let purposes: Vec<_> = Purpose::all()
        .map(|purpose| json!({ "key": purpose.key(), "name": purpose.name() }))
        .collect();
    unkept(json!({ "since": since.0, "purposes": purposes, "hours": hours }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::proxy::{self, Service};

    async fn ask(app: &Router, token: &str, path: &str) -> (StatusCode, Value) {
        let request = Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let answer = app.clone().oneshot(request).await.unwrap();
        let status = answer.status();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn an_admin_sees_what_left_and_no_one_else_does() {
        let pool = crate::db::open_in_memory().await;
        let app = routes(pool.clone());
        let mut tokens = Vec::new();
        for (name, admin) in [("alice", true), ("bob", false)] {
            let user = auth::testing::user(&pool, name, admin).await;
            let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
            tokens.push(token.unwrap().1);
        }
        let (site, _) = proxy::testing::site("hello").await;
        let http = proxy::Http::new(Service::Lyrics, |b| b).unwrap();
        let url = format!("http://{site}/api/get");
        http.get(url)
            .query(&[("q", "a song")])
            .send()
            .await
            .unwrap();

        let list = "/api/v1/admin/outgoing";
        let (status, body) = ask(
            &app,
            &tokens[0],
            &format!("{list}?purpose=lyrics&limit=500"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let ours = body["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sent| sent["port"] == site.port())
            .unwrap();
        assert_eq!(ours["method"], "GET");
        assert_eq!(ours["path"], "/api/get");
        assert_eq!(ours["query"], json!([{ "name": "q", "value": "a song" }]));
        assert_eq!(ours["outcome"], "answered");
        assert_eq!(ours["status"], 200);

        let (_, body) = ask(&app, &tokens[0], &format!("{list}/hours")).await;
        let last = body["hours"].as_array().unwrap().last().unwrap();
        let lyrics = last["purposes"].as_array().unwrap().iter();
        assert!(
            lyrics
                .clone()
                .any(|p| p["purpose"] == "lyrics" && p["requests"].as_u64() > Some(0))
        );
        assert_eq!(
            body["purposes"].as_array().unwrap().len(),
            Purpose::all().count()
        );

        for path in [list.to_owned(), format!("{list}/hours")] {
            assert_eq!(ask(&app, &tokens[1], &path).await.0, StatusCode::FORBIDDEN);
        }
        for wrong in ["limit=0", "limit=501", "purpose=none", "other=1"] {
            let (status, _) = ask(&app, &tokens[0], &format!("{list}?{wrong}")).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
        }
    }
}
