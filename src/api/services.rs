//! Outside services set up from the web UI, for admins: each service with its settings
//! (secrets only said to be set), and saving them, which takes effect without a restart.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router, middleware};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::live::Reload;
use crate::service_check::{self, Checked};
use crate::settings::{self, Refused, ServiceView};

mod folders;

#[derive(Clone)]
struct ServicesState {
    pool: SqlitePool,
    reload: Reload,
}

/// The outside service settings routes, for admins only. Saving asks `reload` to set the
/// services up afresh, so a change takes effect without a restart.
pub fn routes(pool: SqlitePool, reload: Reload) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/settings/seedbox-folders", post(folders::suggest))
        .route("/api/v1/settings/services", get(list))
        .route("/api/v1/settings/services/{key}", put(save))
        .route("/api/v1/settings/services/{key}/test", post(test))
        .route("/api/v1/settings/keys", post(new_key))
        .route(
            "/api/v1/settings/services/{key}/new-values",
            post(new_values),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(ServicesState { pool, reload })
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

async fn list(State(state): State<ServicesState>) -> Result<Json<Vec<ServiceView>>, ApiError> {
    let config = settings::load(&state.pool).await?;
    let stored = settings::stored(&state.pool).await?;
    Ok(Json(settings::views(&config, &stored, &env)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    /// Each setting to change, by its environment variable: a value, or null to clear it.
    values: HashMap<String, Option<String>>,
}

fn refused(refused: Refused) -> ApiError {
    match refused {
        Refused::NoService => ApiError::new(StatusCode::NOT_FOUND, "no such service"),
        Refused::Invalid(why) => ApiError::new(StatusCode::BAD_REQUEST, why),
    }
}

/// Tests a service's connection as it's set up, or as it would be with the body's values
/// (`{values: {...}}`, as saving takes them; nothing is saved).
async fn test(
    State(state): State<ServicesState>,
    Path(key): Path<String>,
    body: Bytes,
) -> Result<Json<Checked>, ApiError> {
    let mut changes: Changes = if body.iter().all(u8::is_ascii_whitespace) {
        Changes {
            values: HashMap::new(),
        }
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, format!("the body: {err}")))?
    };
    // A stored login isn't handed to an address other than the one it was set up for.
    let stored = settings::stored(&state.pool).await?;
    let withheld = match settings::withhold(&key, &mut changes.values, &stored, &env) {
        Ok(withheld) => withheld,
        Err(why) => {
            return Ok(Json(Checked {
                ok: false,
                message: why,
            }));
        }
    };
    let (config, _) = settings::candidate(&state.pool, &key, &changes.values, &env)
        .await?
        .map_err(refused)?;
    let mut checked = service_check::check(&state.pool, &key, &config).await?;
    if !withheld.is_empty() {
        checked.message = format!(
            "{} Stored, but not sent to an address other than the one set up: {}. Enter them to test with them.",
            checked.message,
            withheld.join(", ")
        );
    }
    Ok(Json(checked))
}

/// A new random key, for an API key that Melete and another program share (slskd's, say):
/// 32 bytes as hex. It's made here and kept nowhere.
async fn new_key() -> Result<Json<serde_json::Value>, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no randomness available: {e}"))?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(Json(serde_json::json!({ "key": key })))
}

/// New keys and logins for what runs beside Melete for service `key` (Soulseek, the VPN), to
/// copy into `.env`, Gluetun's roles file and Settings: made here, kept nowhere, never logged.
/// Melete writes neither slskd's nor Gluetun's files itself.
async fn new_values(Path(key): Path<String>) -> Result<Response, ApiError> {
    let made = settings::new_values(&key).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "nothing to make for this service")
    })??;
    let body = Json(serde_json::json!({
        "env": made.env,
        "env_text": made.env_text(),
        "settings": made.settings,
        "files": made.files,
    }));
    // Fresh secrets: kept by no cache on the way.
    Ok(([(header::CACHE_CONTROL, "no-store")], body).into_response())
}

/// Saves a service's settings and sets the services up afresh with them; puts them back as
/// they were when that can't be done.
async fn save(
    State(state): State<ServicesState>,
    Path(key): Path<String>,
    Json(changes): Json<Changes>,
) -> Result<Json<ServiceView>, ApiError> {
    let before = settings::stored(&state.pool).await?;
    settings::save(&state.pool, &key, &changes.values, &env)
        .await?
        .map_err(refused)?;
    let (answer, answered) = tokio::sync::oneshot::channel();
    let rebuilt = match state.reload.send(answer).await {
        Ok(()) => answered
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("the services weren't set up afresh"))),
        Err(_) => Err(anyhow::anyhow!("the services weren't set up afresh")),
    };
    if let Err(err) = rebuilt {
        // Every one of the service's settings: saving may have cleared some it wasn't given,
        // those a removed secret took with it.
        let names: Vec<String> = settings::SERVICES
            .iter()
            .filter(|s| s.key == key)
            .flat_map(|s| s.fields.iter().map(|f| f.name.to_owned()))
            .collect();
        settings::restore(&state.pool, names.iter(), &before).await?;
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("couldn't set it up, so nothing changed: {err:#}"),
        ));
    }
    // Turned on, the search for intros and credits, the making of seek-bar previews and
    // subtitles for new imports start now rather than after the next scan.
    crate::jobs::SEGMENTS.notify_one();
    crate::jobs::TRICKPLAY.notify_one();
    crate::jobs::IMPORT_SUBTITLES.notify_one();
    // Certificates looks again at once: turned on, or set to another domain or CA.
    if key == "certificates" {
        crate::acme::wake();
    }
    // Another country's ratings: every title is judged again now, from what was fetched.
    if changes.values.contains_key(crate::ratings::COUNTRY_SETTING) {
        crate::ratings::reread(&state.pool).await?;
    }
    let config = settings::load(&state.pool).await?;
    let stored = settings::stored(&state.pool).await?;
    settings::views(&config, &stored, &env)
        .into_iter()
        .find(|s| s.key == key)
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such service"))
}

#[cfg(test)]
mod tests {
    mod folder_discovery;
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::db;

    async fn token(pool: &SqlitePool, name: &str, admin: bool) -> String {
        let user = crate::auth::testing::user(pool, name, admin).await;
        auth::issue_token(pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1
    }

    /// A stand-in for the services, answering each rebuild with `works`.
    fn rebuilds(works: bool) -> Reload {
        let (reload, mut asked) =
            tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<anyhow::Result<()>>>(4);
        tokio::spawn(async move {
            while let Some(answer) = asked.recv().await {
                let _ = answer.send(if works {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("Deluge's address won't do"))
                });
            }
        });
        reload
    }

    async fn send(
        app: &Router,
        method: &str,
        uri: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let response = app
            .clone()
            .oneshot(
                request
                    .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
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

    #[tokio::test]
    async fn admins_set_up_services_and_secrets_stay_hidden() {
        let pool = db::open_in_memory().await;
        let (admin, someone) = (
            token(&pool, "admin", true).await,
            token(&pool, "someone", false).await,
        );
        let app = routes(pool.clone(), rebuilds(true));

        let (status, all) = send(&app, "GET", "/api/v1/settings/services", &admin, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(all.as_array().unwrap().len(), settings::SERVICES.len());
        assert_eq!(
            send(&app, "GET", "/api/v1/settings/services", &someone, None)
                .await
                .0,
            StatusCode::FORBIDDEN
        );

        let (status, tmdb) = send(
            &app,
            "PUT",
            "/api/v1/settings/services/tmdb",
            &admin,
            Some(json!({"values": {"MELETE_TMDB_TOKEN": "a-secret-token"}})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{tmdb}");
        assert_eq!(
            (
                &tmdb["on"],
                &tmdb["fields"][0]["set"],
                &tmdb["fields"][0]["value"]
            ),
            (&json!(true), &json!(true), &Value::Null)
        );
        let (_, all) = send(&app, "GET", "/api/v1/settings/services", &admin, None).await;
        assert!(!all.to_string().contains("a-secret-token"));

        for (uri, body, status) in [
            (
                "/api/v1/settings/services/nothing",
                json!({"values": {}}),
                StatusCode::NOT_FOUND,
            ),
            (
                "/api/v1/settings/services/lyrics",
                json!({"values": {"MELETE_LYRICS": "yes"}}),
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/v1/settings/services/lyrics",
                json!({"values": {}, "extra": 1}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            assert_eq!(
                send(&app, "PUT", uri, &admin, Some(body)).await.0,
                status,
                "{uri}"
            );
        }
        assert_eq!(
            send(
                &app,
                "PUT",
                "/api/v1/settings/services/tmdb",
                &someone,
                Some(json!({"values": {}}))
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }

    /// Each service is in one group of a fixed set, which says the page it's on; the groups come
    /// one after another, in their order; and the two pages hold every service once between
    /// them, the Features page only Melete's own, which talk to nothing outside.
    #[tokio::test]
    async fn every_service_is_in_a_group_on_one_of_two_pages() {
        const GROUPS: [(&str, &str); 10] = [
            ("Metadata", "services"),
            ("Lyrics", "services"),
            ("Downloading", "services"),
            ("Sign-in", "services"),
            ("Alerts", "services"),
            ("Watch parties", "services"),
            ("AI", "services"),
            ("Library", "features"),
            ("Playback", "features"),
            ("Music", "features"),
        ];
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let app = routes(pool.clone(), rebuilds(true));
        let (_, all) = send(&app, "GET", "/api/v1/settings/services", &admin, None).await;
        let all = all.as_array().unwrap();
        let mut groups: Vec<usize> = Vec::new();
        for s in all {
            let group = s["group"].as_str().unwrap();
            let at = GROUPS.iter().position(|(g, _)| *g == group);
            let at = at.unwrap_or_else(|| panic!("{}: no such group {group}", s["key"]));
            assert_eq!(s["page"], json!(GROUPS[at].1), "{}", s["key"]);
            assert!(!s["purpose"].as_str().unwrap().is_empty(), "{}", s["key"]);
            if groups.last() != Some(&at) {
                groups.push(at);
            }
        }
        assert!(
            groups.windows(2).all(|w| w[0] < w[1]),
            "each group stands together, in the groups' order: {groups:?}"
        );
        let on = |page: &str| -> Vec<&str> {
            let on_it = all.iter().filter(|s| s["page"] == page);
            on_it.map(|s| s["key"].as_str().unwrap()).collect()
        };
        let (services, mut features) = (on("services"), on("features"));
        let mut every: Vec<&str> = services.iter().chain(&features).copied().collect();
        every.sort_unstable();
        every.dedup();
        assert_eq!(services.len() + features.len(), settings::SERVICES.len());
        assert_eq!(every.len(), settings::SERVICES.len());
        features.sort_unstable();
        let own = [
            "auto_dj",
            "intro_detection",
            "local_ai",
            "make_room",
            "offline_copies",
            "scans",
            "transcoding",
            "trickplay",
        ];
        assert_eq!(features, own);
        for s in all.iter().filter(|s| s["page"] == "features") {
            let about = s["about"].as_str().unwrap().to_lowercase();
            assert_eq!(s["testable"], json!(false), "{}", s["key"]);
            assert!(about.contains("nothing leaves"), "{}", s["key"]);
        }
    }

    #[tokio::test]
    async fn tests_a_connection_with_unsaved_values_and_makes_keys() {
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let app = routes(pool.clone(), rebuilds(true));
        let (status, checked) = send(
            &app,
            "POST",
            "/api/v1/settings/services/tmdb/test",
            &admin,
            None,
        )
        .await;
        assert_eq!(
            (status, &checked["ok"]),
            (StatusCode::OK, &json!(false)),
            "{checked}"
        );
        // As it would be: the address is tried, and nothing's kept.
        let (status, checked) = send(
            &app,
            "POST",
            "/api/v1/settings/services/flaresolverr/test",
            &admin,
            Some(json!({"values": {"MELETE_FLARESOLVERR_URL": "http://127.0.0.1:9"}})),
        )
        .await;
        assert_eq!(
            (status, &checked["ok"]),
            (StatusCode::OK, &json!(false)),
            "{checked}"
        );
        assert!(
            !settings::stored(&pool)
                .await
                .unwrap()
                .contains_key("MELETE_FLARESOLVERR_URL")
        );
        assert_eq!(
            send(
                &app,
                "POST",
                "/api/v1/settings/services/nothing/test",
                &admin,
                None
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        let (status, first) = send(&app, "POST", "/api/v1/settings/keys", &admin, None).await;
        let (_, second) = send(&app, "POST", "/api/v1/settings/keys", &admin, None).await;
        let key = first["key"].as_str().unwrap();
        assert_eq!(status, StatusCode::OK);
        assert!(key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn makes_new_values_for_what_runs_beside_melete_and_keeps_none() {
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let user = token(&pool, "bob", false).await;
        let app = routes(pool.clone(), rebuilds(true));
        let path = "/api/v1/settings/services/vpn/new-values";
        let (status, first) = send(&app, "POST", path, &admin, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(first["env"][0]["name"], "MELETE_GLUETUN_PROXY_PASSWORD");
        assert!(
            first["env_text"]
                .as_str()
                .unwrap()
                .starts_with("MELETE_GLUETUN_PROXY_PASSWORD=")
        );
        assert_eq!(first["settings"][0]["name"], "MELETE_VPN_KEY");
        assert_eq!(first["files"][0]["name"], "gluetun-roles.toml");
        let (_, second) = send(&app, "POST", path, &admin, None).await;
        assert_ne!(first["env"], second["env"], "new each time");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store",
            "fresh secrets aren't cached"
        );
        let (status, slskd) = send(
            &app,
            "POST",
            "/api/v1/settings/services/slskd/new-values",
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(slskd["env"][0]["name"], "MELETE_SLSKD_API_KEY");
        assert_eq!(slskd["files"], json!([]));
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/settings/services/tmdb/new-values",
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&app, "POST", path, &user, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(
            settings::stored(&pool).await.unwrap().is_empty(),
            "kept nowhere"
        );
    }

    #[tokio::test]
    async fn another_ratings_country_counts_for_a_limited_user_at_once() {
        use crate::access::{self, Access, Restriction};
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let child = crate::auth::testing::user(&pool, "child", false).await;
        let limit = Restriction {
            libraries: None,
            max_age: Some(15),
        };
        access::set_restriction(&pool, child.id, Some(&limit))
            .await
            .unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m');
               INSERT INTO tmdb_movies (tmdb_id, title, fetched_at) VALUES (603, 'A', 0);
               INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                   match_status, match_tmdb_id) VALUES (1, 1, 'a', 'A', 1, 'matched', 603);
               INSERT INTO tmdb_ratings (tv, tmdb_id, certifications, age, fetched_at)
                   VALUES (0, 603, '{"US": "R", "GB": "15"}', 17, 0);"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        let sees = || async {
            Access::of(&pool, child.id, false)
                .await
                .unwrap()
                .sees_movie(&pool, 1)
                .await
                .unwrap()
        };
        assert!(!sees().await, "rated R in the United States");
        let app = routes(pool.clone(), rebuilds(true));
        let put = |country: &'static str| {
            send(
                &app,
                "PUT",
                "/api/v1/settings/services/tmdb",
                &admin,
                Some(json!({"values": {"MELETE_RATINGS_COUNTRY": country}})),
            )
        };
        let (status, said) = put("XX").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{said}");
        assert!(!sees().await);
        let (status, tmdb) = put("GB").await;
        assert_eq!(status, StatusCode::OK, "{tmdb}");
        assert_eq!(tmdb["fields"][2]["value"], json!("GB"));
        assert_eq!(
            tmdb["fields"][2]["input"]["choice"]["options"][0]["value"],
            json!("US")
        );
        assert!(
            sees().await,
            "15 in the United Kingdom, with nothing fetched"
        );
    }

    #[tokio::test]
    async fn a_change_that_cant_be_set_up_is_put_back() {
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let app = routes(pool.clone(), rebuilds(false));
        let (status, said) = send(
            &app,
            "PUT",
            "/api/v1/settings/services/lyrics",
            &admin,
            Some(json!({"values": {"MELETE_LYRICS": "lrclib"}})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            said["error"]
                .as_str()
                .unwrap()
                .contains("nothing changed: Deluge's address won't do")
        );
        assert!(
            !settings::stored(&pool)
                .await
                .unwrap()
                .contains_key("MELETE_LYRICS")
        );
    }

    /// A removed key that took its model with it, put back with the model when the services
    /// can't be set up without it.
    #[tokio::test]
    async fn what_a_removed_secret_took_is_put_back_too() {
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let uri = "/api/v1/settings/services/openrouter";
        let set_up = json!({"values": {
            "MELETE_OPENROUTER_KEY": "k",
            "MELETE_OPENROUTER_MODEL": "vendor/model",
        }});
        let working = routes(pool.clone(), rebuilds(true));
        let (status, view) = send(&working, "PUT", uri, &admin, Some(set_up)).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(
            view["fields"][0]["clears"],
            json!(["MELETE_OPENROUTER_MODEL"])
        );

        let removed = json!({"values": {"MELETE_OPENROUTER_KEY": null}});
        let failing = routes(pool.clone(), rebuilds(false));
        let (status, _) = send(&failing, "PUT", uri, &admin, Some(removed.clone())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let kept = settings::stored(&pool).await.unwrap();
        assert_eq!(kept["MELETE_OPENROUTER_KEY"], "k");
        assert_eq!(kept["MELETE_OPENROUTER_MODEL"], "vendor/model");

        let (status, view) = send(&working, "PUT", uri, &admin, Some(removed)).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["on"], json!(false));
        assert_eq!(view["fields"][1]["set"], json!(false));
    }

    #[tokio::test]
    async fn the_proxy_is_admins_only_and_its_login_never_shown() {
        let pool = db::open_in_memory().await;
        let (admin, someone) = (
            token(&pool, "admin", true).await,
            token(&pool, "someone", false).await,
        );
        let app = routes(pool.clone(), rebuilds(true));
        let gone = crate::proxy::testing::nothing_at().await;
        let values = json!({"values": {
            "MELETE_PROXY_HOST": gone.ip().to_string(),
            "MELETE_PROXY_PORT": gone.port().to_string(),
            "MELETE_PROXY_USERNAME": "alice",
            "MELETE_PROXY_PASSWORD": "the-proxy-password",
            "MELETE_PROXY_TMDB": "on",
        }});
        for (method, uri) in [
            ("GET", "/api/v1/settings/services"),
            ("PUT", "/api/v1/settings/services/proxy"),
            ("POST", "/api/v1/settings/services/proxy/test"),
        ] {
            let (status, _) = send(&app, method, uri, &someone, Some(values.clone())).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
        assert!(
            !settings::stored(&pool)
                .await
                .unwrap()
                .contains_key("MELETE_PROXY_HOST")
        );

        // Tested before it's saved: the proxy is named, its login isn't.
        let test = "/api/v1/settings/services/proxy/test";
        let (status, tested) = send(&app, "POST", test, &admin, Some(values.clone())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(tested["ok"], json!(false));
        let message = tested["message"].as_str().unwrap();
        let named = format!("The proxy at socks5h://{gone} doesn't answer");
        assert!(message.starts_with(&named), "{message}");

        let uri = "/api/v1/settings/services/proxy";
        let (status, proxy) = send(&app, "PUT", uri, &admin, Some(values)).await;
        assert_eq!(status, StatusCode::OK, "{proxy}");
        let password = proxy["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "MELETE_PROXY_PASSWORD")
            .unwrap();
        assert_eq!(
            (&password["set"], &password["value"]),
            (&json!(true), &Value::Null)
        );
        assert_eq!(proxy["on"], json!(true));
        let (_, all) = send(&app, "GET", "/api/v1/settings/services", &admin, None).await;
        for said in [&tested, &proxy, &all] {
            assert!(!said.to_string().contains("the-proxy-password"), "{said}");
        }
        assert!(!tested.to_string().contains("alice"));

        // Without a proxy, nothing can be switched on to go through one.
        let cleared = json!({"values": {"MELETE_PROXY_HOST": null, "MELETE_PROXY_PORT": null}});
        let (status, said) = send(&app, "PUT", uri, &admin, Some(cleared)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error = said["error"].as_str().unwrap();
        assert!(
            error.contains("MELETE_PROXY_TMDB is on, but no proxy is set"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_test_at_a_new_address_leaves_the_stored_login_out() {
        let pool = db::open_in_memory().await;
        let admin = token(&pool, "admin", true).await;
        let app = routes(pool.clone(), rebuilds(true));
        let gone = crate::proxy::testing::nothing_at().await;
        let stored = json!({"values": {
            "MELETE_PROXY_HOST": "127.0.0.1",
            "MELETE_PROXY_PORT": gone.port().to_string(),
            "MELETE_PROXY_USERNAME": "alice",
            "MELETE_PROXY_PASSWORD": "the-proxy-password",
        }});
        let uri = "/api/v1/settings/services/proxy";
        let (status, _) = send(&app, "PUT", uri, &admin, Some(stored)).await;
        assert_eq!(status, StatusCode::OK);

        // Someone else's proxy, which would take the login if it were offered.
        let wants = Some(("alice", "the-proxy-password"));
        let (elsewhere, seen) = crate::proxy::testing::socks5(wants, "203.0.113.7").await;
        let moved = json!({"values": {"MELETE_PROXY_PORT": elsewhere.port().to_string()}});
        let test = "/api/v1/settings/services/proxy/test";
        let (status, tested) = send(&app, "POST", test, &admin, Some(moved)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(tested["ok"], json!(false));
        let message = tested["message"].as_str().unwrap();
        assert!(
            message.ends_with(
                "Stored, but not sent to an address other than the one set up: Username, Password. Enter them to test with them."
            ),
            "{message}"
        );
        assert!(seen.lock().unwrap().logins.is_empty(), "no login offered");
    }
}
