//! Searching for everything missing in an area at once (admins only): starting a run,
//! watching it, and stopping it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_admin};
use crate::search_missing::{self, Already, Area, Goal, MissingSearch, NotStopped, Sources};

mod show_audio;

#[derive(Clone)]
struct RunState {
    pool: SqlitePool,
    sources: Sources,
}

/// Starting, watching and stopping searches for what's missing, for admins only.
pub fn routes(pool: SqlitePool, sources: Sources) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/missing-searches", get(latest).post(missing))
        .route("/api/v1/missing-searches/{id}", get(one))
        .route("/api/v1/missing-searches/{id}/stop", post(stop))
        .route("/api/v1/cutoff-searches", post(below_cutoff))
        .route("/api/v1/wanted/songs/missing-search", post(missing_songs))
        .route(
            "/api/v1/wanted/series/{id}/missing-search",
            post(show_missing),
        )
        .route(
            "/api/v1/wanted/series/{id}/upgrade-search",
            post(show_audio::show_upgrades),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(RunState { pool, sources })
}

#[derive(Deserialize)]
struct Start {
    area: String,
}

const AREAS: &str = "area is movies, series, albums or books";

/// Starts a run for what's missing in an area.
async fn missing(
    state: State<RunState>,
    current: Extension<CurrentUser>,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    let Some(area) = Area::parse(&body.area) else {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, AREAS));
    };
    start(state, current, area, Goal::Missing).await
}

/// Starts a run for every wanted song that's missing, on Soulseek.
async fn missing_songs(
    state: State<RunState>,
    current: Extension<CurrentUser>,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    start(state, current, Area::Songs, Goal::Missing).await
}

/// Starts a run for upgrades of what's below its cutoff in an area; music isn't upgraded.
async fn below_cutoff(
    state: State<RunState>,
    current: Extension<CurrentUser>,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    let area = match Area::parse(&body.area) {
        Some(Area::Albums) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "music isn't upgraded, so no album is below a cutoff",
            ));
        }
        Some(Area::Books) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "books have no cutoff; better copies are looked for with what's missing",
            ));
        }
        Some(area) => area,
        None => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "area is movies or series",
            ));
        }
    };
    start(state, current, area, Goal::CutoffUnmet).await
}

async fn start(
    State(state): State<RunState>,
    Extension(current): Extension<CurrentUser>,
    area: Area,
    goal: Goal,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    let (pool, sources) = (&state.pool, state.sources.clone());
    match search_missing::start_for(pool, sources, area, goal, current.user.id).await? {
        Ok(run) => Ok((StatusCode::ACCEPTED, Json(run))),
        Err(Already(id)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "a search in this area is under way already (missing search {id}); stop it or wait for it to finish"
            ),
        )),
    }
}

/// Starts a run for everything one wanted series is missing, from its page.
async fn show_missing(
    state: State<RunState>,
    current: Extension<CurrentUser>,
    Path(show): Path<i64>,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    start_show(state, current, show, Goal::Missing).await
}

/// Starts a run for one wanted series alone, which is the series area's one run.
async fn start_show(
    State(state): State<RunState>,
    Extension(current): Extension<CurrentUser>,
    show: i64,
    goal: Goal,
) -> Result<(StatusCode, Json<MissingSearch>), ApiError> {
    let wanted: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM wanted_series WHERE id = ?)")
            .bind(show)
            .fetch_one(&state.pool)
            .await?;
    if !wanted {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such wanted series",
        ));
    }
    let (pool, sources) = (&state.pool, state.sources.clone());
    match search_missing::start_show(pool, sources, goal, show, current.user.id).await? {
        Ok(run) => Ok((StatusCode::ACCEPTED, Json(run))),
        Err(Already(id)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "a search for series is under way already (missing search {id}); stop it or wait for it to finish"
            ),
        )),
    }
}

async fn latest(State(state): State<RunState>) -> Result<Json<Vec<MissingSearch>>, ApiError> {
    Ok(Json(search_missing::latest(&state.pool).await?))
}

async fn one(
    State(state): State<RunState>,
    Path(id): Path<i64>,
) -> Result<Json<MissingSearch>, ApiError> {
    search_missing::get(&state.pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such missing search"))
}

async fn stop(
    State(state): State<RunState>,
    Path(id): Path<i64>,
) -> Result<Json<MissingSearch>, ApiError> {
    match search_missing::stop(&state.pool, id).await? {
        Ok(run) => Ok(Json(run)),
        Err(NotStopped::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such missing search",
        )),
        Err(NotStopped::Finished) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "it has finished already",
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::db;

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
        let request = request
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn songs_are_searched_for_by_a_request_of_their_own() {
        let pool = db::open_in_memory().await;
        let admin = crate::auth::testing::user(&pool, "admin", true).await;
        let (_, token) = auth::issue_token(&pool, admin.id, TokenKind::Session, "t")
            .await
            .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool, sources);
        let path = "/api/v1/wanted/songs/missing-search";
        let (status, run) = send(&app, "POST", path, &token, None).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(
            (&run["area"], &run["goal"]),
            (&json!("songs"), &json!("missing"))
        );
    }

    #[tokio::test]
    async fn admins_start_watch_and_stop_a_search_for_everything_missing() {
        let pool = db::open_in_memory().await;
        let mut tokens = Vec::new();
        for (name, admin) in [("admin", true), ("viewer", false)] {
            let user = crate::auth::testing::user(&pool, name, admin).await;
            tokens.push(
                auth::issue_token(&pool, user.id, TokenKind::Session, "t")
                    .await
                    .unwrap()
                    .1,
            );
        }
        let (admin, viewer) = (tokens[0].clone(), tokens[1].clone());
        // A monitored movie with no profile: searched for, and noted as not searchable.
        sqlx::query(
            "INSERT INTO wanted_movies (tmdb_id, title, monitored, source, added_at)
             VALUES (1, 'Dune', 1, 'manual', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool, sources);

        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/missing-searches",
            &admin,
            Some(json!({ "area": "songs" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, run) = send(
            &app,
            "POST",
            "/api/v1/missing-searches",
            &admin,
            Some(json!({ "area": "movies" })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(run["started_by"], "admin");
        let id = run["id"].as_i64().unwrap();
        let mut run = run;
        for _ in 0..500 {
            if run["state"] != "running" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            run = send(
                &app,
                "GET",
                &format!("/api/v1/missing-searches/{id}"),
                &admin,
                None,
            )
            .await
            .1;
        }
        assert_eq!(run["state"], "done", "{run}");
        assert_eq!(run["total"], 1);
        assert_eq!(run["searched"], 0);
        assert!(
            run["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n.as_str().unwrap().starts_with("Dune: ")),
            "{run}"
        );
        let (_, latest) = send(&app, "GET", "/api/v1/missing-searches", &admin, None).await;
        assert_eq!(latest.as_array().unwrap().len(), 1);
        let (status, _) = send(
            &app,
            "POST",
            &format!("/api/v1/missing-searches/{id}/stop"),
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "finished already");
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/missing-searches/99/stop",
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        for (method, uri) in [
            ("GET", "/api/v1/missing-searches"),
            ("POST", "/api/v1/missing-searches"),
            ("POST", "/api/v1/missing-searches/1/stop"),
        ] {
            let (status, _) = send(
                &app,
                method,
                uri,
                &viewer,
                Some(json!({ "area": "movies" })),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }

    #[tokio::test]
    async fn a_run_for_upgrades_names_its_goal_and_music_has_none() {
        let pool = db::open_in_memory().await;
        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let (_, admin) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool, sources);
        let start = |area: &str| {
            let body = json!({ "area": area });
            send(&app, "POST", "/api/v1/cutoff-searches", &admin, Some(body))
        };
        let (status, run) = start("series").await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(run["goal"], "cutoff_unmet");
        for refused in ["albums", "songs"] {
            let (status, body) = start(refused).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}: {body}");
        }
        let (_, latest) = send(&app, "GET", "/api/v1/missing-searches", &admin, None).await;
        assert_eq!(latest[0]["goal"], "cutoff_unmet");
    }

    #[tokio::test]
    async fn books_have_a_run_for_whats_missing_and_none_for_upgrades() {
        let pool = db::open_in_memory().await;
        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let (_, admin) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool, sources);
        let body = Some(json!({ "area": "books" }));
        let (status, body_said) = send(
            &app,
            "POST",
            "/api/v1/cutoff-searches",
            &admin,
            body.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body_said}");
        let (status, run) = send(&app, "POST", "/api/v1/missing-searches", &admin, body).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(
            (&run["area"], &run["goal"]),
            (&json!("books"), &json!("missing"))
        );
    }

    #[tokio::test]
    async fn a_series_page_starts_a_search_for_that_series_alone() {
        let pool = db::open_in_memory().await;
        let mut tokens = Vec::new();
        for (name, admin) in [("admin", true), ("viewer", false)] {
            let user = crate::auth::testing::user(&pool, name, admin).await;
            tokens.push(
                auth::issue_token(&pool, user.id, TokenKind::Session, "t")
                    .await
                    .unwrap()
                    .1,
            );
        }
        let (admin, viewer) = (tokens[0].clone(), tokens[1].clone());
        sqlx::query(
            "INSERT INTO wanted_series (id, tvdb_id, title, monitored, series_type, source,
                 added_at) VALUES (7, 1, 'Frieren', 1, 'anime', 'manual', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool, sources);
        let path = "/api/v1/wanted/series/7/missing-search";
        let (status, _) = send(&app, "POST", path, &viewer, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(
            &app,
            "POST",
            "/api/v1/wanted/series/8/missing-search",
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, run) = send(&app, "POST", path, &admin, None).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(
            (&run["area"], &run["goal"], &run["wanted_series_id"]),
            (&json!("series"), &json!("missing"), &json!(7))
        );
    }

    #[tokio::test]
    async fn a_series_page_saves_its_own_audio_and_searches_for_its_upgrades() {
        let pool = db::open_in_memory().await;
        let mut tokens = Vec::new();
        for (name, admin) in [("admin", true), ("viewer", false)] {
            let user = crate::auth::testing::user(&pool, name, admin).await;
            tokens.push(
                auth::issue_token(&pool, user.id, TokenKind::Session, "t")
                    .await
                    .unwrap()
                    .1,
            );
        }
        let (admin, viewer) = (tokens[0].clone(), tokens[1].clone());
        sqlx::query(
            "INSERT INTO wanted_series (id, tvdb_id, title, monitored, series_type, source,
                 added_at) VALUES (7, 1, 'Frieren', 1, 'anime', 'manual', 0);
             INSERT INTO downloads (infohash, title, wanted_series_id, decision, state, added_at,
                 updated_at) VALUES (lower(hex(randomblob(20))), 'Before', 7, '{}', 'imported', 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let sources = Sources {
            tmdb: None,
            slskd: None,
            pipeline: None,
            pace: Duration::ZERO,
        };
        let app = routes(pool.clone(), sources);
        let path = "/api/v1/wanted/series/7/upgrade-search";
        let choice = json!({ "audio": "eng", "lowest": 1080 });
        let (status, _) = send(&app, "POST", path, &viewer, Some(choice.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        for bad in [
            json!({ "audio": "pt-BR", "lowest": null }),
            json!({ "audio": "english!", "lowest": null }),
            json!({ "audio": "en", "lowest": 1000 }),
        ] {
            let (status, said) = send(&app, "POST", path, &admin, Some(bad.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {said}");
        }
        let other = "/api/v1/wanted/series/8/upgrade-search";
        let (status, _) = send(&app, "POST", other, &admin, Some(choice.clone())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let saved = || async {
            sqlx::query_as::<_, (Option<String>, Option<i64>)>(
                "SELECT audio_language, lowest_resolution FROM wanted_series WHERE id = 7",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        assert_eq!(saved().await, (None, None), "nothing saved when refused");

        let (status, run) = send(&app, "POST", path, &admin, Some(choice)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{run}");
        assert_eq!(
            (&run["area"], &run["goal"], &run["wanted_series_id"]),
            (&json!("series"), &json!("cutoff_unmet"), &json!(7))
        );
        assert_eq!(saved().await, (Some("en".into()), Some(1080)));
        // What was imported before the choice isn't checked for it.
        let checked: Option<i64> =
            sqlx::query_scalar("SELECT audio_checked_at FROM downloads WHERE title = 'Before'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(checked.is_some());
    }
}
