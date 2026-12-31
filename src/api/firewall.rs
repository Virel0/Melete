//! `GET` and `PUT /api/v1/admin/firewall` (admins only): what Melete's firewall allows, and
//! changing it, which takes the admin's password again: a session alone can't open a way out.

use std::collections::BTreeMap;

use axum::extract::{Extension, State};
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, password_again, require_admin};
use super::{ApiError, bad_request};
use crate::firewall::{self, Change, WEBHOOK, known};
use crate::outgoing::Purpose;

pub fn routes(auth: AppState) -> Router {
    Router::new()
        .route("/api/v1/admin/firewall", get(show).put(change))
        .route_layer(middleware::from_fn_with_state(auth.clone(), require_admin))
        .with_state(auth)
}

/// An address of one purpose's.
#[derive(Debug, Default, Serialize)]
struct Host {
    allowed: bool,
    /// Whether something that's set up uses it now.
    in_use: bool,
    /// How often it was refused since the server started, and when last.
    refused: u64,
    refused_at: Option<i64>,
}

/// The firewall as it stands: on or off, and every address known, allowed or refused.
async fn standing(pool: &SqlitePool) -> Result<serde_json::Value, ApiError> {
    let rules = firewall::rules();
    let webhook = known::webhook(pool).await?;
    let mut hosts: BTreeMap<(Purpose, String), Host> = BTreeMap::new();
    for (named, in_use) in known::hosts(pool).await? {
        hosts.entry(named).or_default().in_use = in_use;
    }
    for (purpose, host) in rules.allowed().filter(|(p, _)| *p != Purpose::Webhook) {
        let host = hosts.entry((purpose, host.to_owned())).or_default();
        host.allowed = true;
    }
    if let Some(set) = &webhook {
        let host = hosts.entry((Purpose::Webhook, WEBHOOK.to_owned()));
        host.or_default().allowed = rules.allows(Purpose::Webhook, set);
    }
    for (purpose, host, refusals) in firewall::refused() {
        let host = hosts.entry((purpose, host)).or_default();
        host.refused = refusals.times;
        host.refused_at = Some(refusals.last);
    }
    let purposes: Vec<_> = Purpose::all()
        .map(|purpose| {
            let hosts: Vec<_> = hosts
                .iter()
                .filter(|((of, _), _)| *of == purpose)
                .map(|((_, name), host)| {
                    let mut one = serde_json::json!(host);
                    one["host"] = name.as_str().into();
                    one
                })
                .collect();
            serde_json::json!({ "key": purpose.key(), "name": purpose.name(), "hosts": hosts })
        })
        .collect();
    Ok(serde_json::json!({ "on": rules.on, "purposes": purposes }))
}

async fn show(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(standing(&state.pool).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    purpose: String,
    host: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The caller's password, entered again.
    password: String,
    on: Option<bool>,
    #[serde(default)]
    allow: Vec<Address>,
    #[serde(default)]
    forbid: Vec<Address>,
}

/// How many addresses one change may name.
const MOST: usize = 500;

/// `address` as the rules take it; `webhook` is the host of the one set now.
fn named(address: &Address, webhook: Option<&str>) -> Result<(Purpose, String), ApiError> {
    let purpose =
        Purpose::of(&address.purpose).ok_or_else(|| bad_request("there's no such purpose"))?;
    let host = match purpose {
        Purpose::Webhook if address.host == WEBHOOK => webhook.map(str::to_owned),
        Purpose::Webhook => return Err(bad_request("the webhook's host is given as webhook")),
        _ => firewall::host(&address.host),
    };
    let host = host.ok_or_else(|| {
        bad_request(match purpose {
            Purpose::Webhook => "no webhook is set",
            _ => "a host is a name or an IP address alone, without http://, a port or a path; *.example.org stands for every name under example.org",
        })
    })?;
    Ok((purpose, host))
}

/// Saves a change once the caller has entered their password again.
async fn change(
    State(state): State<AppState>,
    Extension(current): Extension<CurrentUser>,
    Json(asked): Json<Asked>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if asked.allow.len() + asked.forbid.len() > MOST {
        return Err(bad_request("a change takes at most 500 addresses"));
    }
    password_again(&state, &current, asked.password).await?;
    let webhook = known::webhook(&state.pool).await?;
    let mut change = Change {
        on: asked.on,
        ..Change::default()
    };
    for address in &asked.allow {
        change.allow.push(named(address, webhook.as_deref())?);
    }
    for address in &asked.forbid {
        // Any webhook allowed before is taken away, set or not.
        change.forbid.push(named(address, Some(WEBHOOK))?);
    }
    let (allowed, forbidden) = (change.allow.len(), change.forbid.len());
    firewall::change(&state.pool, change).await?;
    tracing::info!(
        on = firewall::rules().on,
        allowed,
        forbidden,
        "an admin changed the firewall"
    );
    Ok(Json(standing(&state.pool).await?))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::outgoing::Purpose;
    use crate::proxy::Service;

    const AT: &str = "/api/v1/admin/firewall";

    async fn ask(app: &Router, token: &str, change: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(if change.is_some() { "PUT" } else { "GET" })
            .uri(AT)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(change.map_or_else(Body::empty, |c| Body::from(c.to_string())))
            .unwrap();
        let answer = app.clone().oneshot(request).await.unwrap();
        let status = answer.status();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// `host`'s entry under `purpose` in an answer.
    fn entry<'a>(body: &'a Value, purpose: &str, host: &str) -> Option<&'a Value> {
        let purposes = body["purposes"].as_array().unwrap();
        let of = purposes.iter().find(|p| p["key"] == purpose).unwrap();
        let hosts = of["hosts"].as_array().unwrap();
        hosts.iter().find(|h| h["host"] == host)
    }

    fn documented(schema: &str, value: &Value) {
        let spec: Value = serde_json::from_str(crate::api::OPENAPI).unwrap();
        let fields = spec["components"]["schemas"][schema]["properties"].as_object();
        let mut fields: Vec<_> = fields.unwrap().keys().collect();
        let mut given: Vec<_> = value.as_object().unwrap().keys().collect();
        fields.sort();
        given.sort();
        assert_eq!(given, fields, "{schema}");
    }

    struct Setting {
        app: Router,
        pool: SqlitePool,
        password: String,
        admin: String,
        other: String,
    }

    async fn setting() -> Setting {
        let pool = crate::db::open_in_memory().await;
        let password = auth::generate_password().unwrap();
        let mut tokens = Vec::new();
        for (name, admin) in [("alice", true), ("bob", false)] {
            let user = auth::create_user(&pool, name, password.clone(), admin).await;
            let id = user.unwrap().unwrap().id;
            let token = auth::issue_token(&pool, id, TokenKind::Session, "t").await;
            tokens.push(token.unwrap().1);
        }
        let app = routes(AppState {
            pool: pool.clone(),
            limiter: std::sync::Arc::default(),
        });
        Setting {
            app,
            pool,
            password,
            other: tokens.pop().unwrap(),
            admin: tokens.pop().unwrap(),
        }
    }

    #[tokio::test]
    async fn an_admin_changes_it_with_their_password() {
        let s = setting().await;
        firewall::testing::alone(async {
            let (status, body) = ask(&s.app, &s.admin, None).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["on"], false);
            documented("Firewall", &body);
            documented(
                "FirewallHost",
                entry(&body, "tmdb", "image.tmdb.org").unwrap(),
            );
            let known = entry(&body, "lyrics", "lrclib.net").unwrap();
            assert_eq!(known["allowed"], false);

            let change = json!({
                "password": s.password,
                "on": true,
                "allow": [
                    { "purpose": "lyrics", "host": "lrclib.net" },
                    { "purpose": "indexers", "host": "*.Example.org" },
                ],
            });
            let (status, body) = ask(&s.app, &s.admin, Some(change)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["on"], true);
            assert_eq!(
                entry(&body, "lyrics", "lrclib.net").unwrap()["allowed"],
                true
            );
            assert_eq!(
                entry(&body, "indexers", "*.example.org").unwrap()["allowed"],
                true
            );
            let lyrics = Purpose::Service(Service::Lyrics);
            assert!(firewall::check(lyrics, "lrclib.net").is_ok());
            assert!(firewall::check(lyrics, "api-refused.example").is_err());
            let (_, body) = ask(&s.app, &s.admin, None).await;
            let refused = entry(&body, "lyrics", "api-refused.example").unwrap();
            assert_eq!(
                (&refused["allowed"], &refused["refused"]),
                (&json!(false), &json!(1))
            );
            assert!(refused["refused_at"].as_i64() > Some(0));

            let back = json!({
                "password": s.password,
                "forbid": [{ "purpose": "lyrics", "host": "lrclib.net" }],
            });
            let (_, body) = ask(&s.app, &s.admin, Some(back)).await;
            assert_eq!(body["on"], true, "left as it was");
            assert_eq!(
                entry(&body, "lyrics", "lrclib.net").unwrap()["allowed"],
                false
            );
        })
        .await;
    }

    #[tokio::test]
    async fn no_one_changes_it_without_the_password_or_being_an_admin() {
        let s = setting().await;
        firewall::testing::alone(async {
            assert_eq!(ask(&s.app, &s.other, None).await.0, StatusCode::FORBIDDEN);
            let on = |password: &str| json!({ "password": password, "on": true });
            let (status, _) = ask(&s.app, &s.other, Some(on(&s.password))).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            let (status, _) = ask(&s.app, &s.admin, Some(json!({ "on": true }))).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            let wrong = auth::generate_password().unwrap();
            for _ in 0..5 {
                let (status, _) = ask(&s.app, &s.admin, Some(on(&wrong))).await;
                assert_eq!(status, StatusCode::FORBIDDEN);
            }
            let (status, _) = ask(&s.app, &s.admin, Some(on(&s.password))).await;
            assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
            assert!(!firewall::rules().on);
        })
        .await;
    }

    #[tokio::test]
    async fn a_wrong_address_changes_nothing() {
        let s = setting().await;
        firewall::testing::alone(async {
            for (purpose, host) in [
                ("none", "example.org"),
                ("lyrics", "https://example.org"),
                ("lyrics", "*"),
                ("webhook", "alerts.example"),
                ("webhook", "webhook"),
            ] {
                let change = json!({
                    "password": s.password,
                    "on": true,
                    "allow": [
                        { "purpose": "lyrics", "host": "lrclib.net" },
                        { "purpose": purpose, "host": host },
                    ],
                });
                let (status, _) = ask(&s.app, &s.admin, Some(change)).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{purpose} {host}");
            }
            assert_eq!(*firewall::rules(), firewall::Rules::default());
        })
        .await;
    }

    #[tokio::test]
    async fn the_webhook_is_allowed_without_naming_its_host() {
        let s = setting().await;
        let set = |address: &'static str| {
            sqlx::query(
                "INSERT OR REPLACE INTO settings (name, value, updated_at) VALUES (?, ?, 0)",
            )
            .bind("MELETE_ALERT_WEBHOOK_URL")
            .bind(address)
            .execute(&s.pool)
        };
        firewall::testing::alone(async {
            set("https://alerts.example/topic").await.unwrap();
            let change = json!({
                "password": s.password,
                "on": true,
                "allow": [{ "purpose": "webhook", "host": "webhook" }],
            });
            let (status, body) = ask(&s.app, &s.admin, Some(change)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(entry(&body, "webhook", "webhook").unwrap()["allowed"], true);
            assert!(!body.to_string().contains("alerts.example"));
            assert!(firewall::check(Purpose::Webhook, "alerts.example").is_ok());
            // Set to another address, it has to be allowed again.
            set("https://elsewhere.example/topic").await.unwrap();
            let (_, body) = ask(&s.app, &s.admin, None).await;
            assert_eq!(
                entry(&body, "webhook", "webhook").unwrap()["allowed"],
                false
            );
        })
        .await;
    }
}
