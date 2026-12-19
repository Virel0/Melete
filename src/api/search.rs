//! Searching indexers for wanted titles (admins only), and reading past searches. Results come
//! with their decisions and reasons; download links never leave the server.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::search::{self, Refused, SearchView, Target};
use crate::torznab;

#[derive(Clone)]
struct SearchState {
    pool: SqlitePool,
    /// For checking a movie named with a year one off.
    tmdb: Option<Arc<crate::tmdb::Client>>,
    /// Soulseek, asked beside the indexers for albums.
    slskd: Option<Arc<crate::slskd::Client>>,
}

/// The indexer search routes, for admins only.
pub fn routes(
    pool: SqlitePool,
    tmdb: Option<Arc<crate::tmdb::Client>>,
    slskd: Option<Arc<crate::slskd::Client>>,
) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/wanted/movies/{id}/search", post(search_movie))
        .route("/api/v1/wanted/series/{id}/search", post(search_series))
        .route("/api/v1/wanted/albums/{id}/search", post(search_album))
        .route("/api/v1/wanted/songs/{id}/search", post(search_song))
        .route("/api/v1/wanted/books/{id}/search", post(search_book))
        .route("/api/v1/wanted/comics/{id}/search", post(search_comic))
        .route("/api/v1/searches/{id}", get(one))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(SearchState { pool, tmdb, slskd })
}

async fn run(state: &SearchState, target: Target) -> Result<Json<SearchView>, ApiError> {
    let client = torznab::Client::new()?;
    let searched = search::search(&state.pool, &client, state.tmdb.as_deref(), target).await?;
    view(&state.pool, searched).await
}

/// A finished search as shown, or why it couldn't run.
async fn view(
    pool: &SqlitePool,
    searched: Result<i64, Refused>,
) -> Result<Json<SearchView>, ApiError> {
    let id = match searched {
        Ok(id) => id,
        Err(refused @ Refused::NotWanted) => {
            return Err(ApiError::new(StatusCode::NOT_FOUND, refused.to_string()));
        }
        Err(refused) => return Err(ApiError::new(StatusCode::CONFLICT, refused.to_string())),
    };
    let view = search::get(pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("search {id} vanished"))?;
    Ok(Json(view))
}

/// Searches every indexer's music categories, and Soulseek when slskd is set up, for a wanted
/// album.
async fn search_album(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    let client = torznab::Client::new()?;
    let searched =
        crate::album_search::search(&state.pool, &client, state.slskd.as_deref(), id).await?;
    view(&state.pool, searched).await
}

/// Searches every indexer's categories for its kind, and Soulseek when slskd is set up, for a
/// wanted book or audiobook.
async fn search_book(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    let client = torznab::Client::new()?;
    let target = crate::book_search::Target::Book(id);
    let slskd = state.slskd.as_deref();
    view(
        &state.pool,
        crate::book_search::search(&state.pool, &client, slskd, target).await?,
    )
    .await
}

/// Searches every indexer's comics category, and Soulseek when slskd is set up, for a wanted
/// comic series.
async fn search_comic(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    let client = torznab::Client::new()?;
    let target = crate::book_search::Target::Comic(id);
    let slskd = state.slskd.as_deref();
    view(
        &state.pool,
        crate::book_search::search(&state.pool, &client, slskd, target).await?,
    )
    .await
}

/// Searches Soulseek for a wanted song; songs are found only there.
async fn search_song(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    let Some(slskd) = state.slskd.as_deref() else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "songs are searched for on Soulseek, and slskd isn't set up (MELETE_SLSKD_URL)",
        ));
    };
    let searched = crate::song_search::search(&state.pool, slskd, id).await?;
    view(&state.pool, searched).await
}

async fn search_movie(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    run(&state, Target::Movie(id)).await
}

#[derive(Deserialize)]
struct SeriesSearch {
    season: i64,
    /// Leave out to search for the whole season.
    episode: Option<i64>,
    /// A release group to turn down: the one whose copy has no styled subtitles.
    avoid_group: Option<String>,
}

async fn search_series(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
    Json(request): Json<SeriesSearch>,
) -> Result<Json<SearchView>, ApiError> {
    if !(0..=10_000).contains(&request.season)
        || request.episode.is_some_and(|e| !(0..=100_000).contains(&e))
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "season or episode is out of range",
        ));
    }
    let target = Target::Series {
        id,
        season: request.season,
        episode: request.episode,
    };
    let Some(group) = request.avoid_group else {
        return run(&state, target).await;
    };
    let group = group.trim();
    if group.is_empty() || group.chars().count() > 100 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "avoid_group is a release group's name, up to 100 characters",
        ));
    }
    let client = torznab::Client::new()?;
    let searched =
        search::search_avoiding(&state.pool, &client, state.tmdb.as_deref(), target, group).await?;
    view(&state.pool, searched).await
}

async fn one(
    State(state): State<SearchState>,
    Path(id): Path<i64>,
) -> Result<Json<SearchView>, ApiError> {
    search::get(&state.pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such search"))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{self, TokenKind};
    use crate::db;

    #[tokio::test]
    async fn songs_are_searched_for_only_through_slskd() {
        let pool = db::open_in_memory().await;
        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/wanted/songs/1/search")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = routes(pool, None, None).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("slskd isn't set up"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn a_group_to_turn_down_must_be_named() {
        let pool = db::open_in_memory().await;
        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let app = routes(pool, None, None);
        for group in [" ", &"x".repeat(101)] {
            let body = serde_json::json!({ "season": 1, "episode": 2, "avoid_group": group });
            let request = Request::builder()
                .method("POST")
                .uri("/api/v1/wanted/series/1/search")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{group:?}");
        }
    }

    #[tokio::test]
    async fn a_wanted_book_or_comic_is_searched_for_on_its_kinds_indexers() {
        let pool = db::open_in_memory().await;
        let user = crate::auth::testing::user(&pool, "admin", true).await;
        let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap()
            .1;
        let post = |uri: &str| {
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        let app = routes(pool.clone(), None, None);
        let response = app
            .clone()
            .oneshot(post("/api/v1/wanted/books/4/search"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "no such book");
        sqlx::raw_sql(
            "INSERT INTO wanted_books (id, kind, title, author, key, monitored, added_at)
                 VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 1, 0);
             INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new,
                 added_at)
                 VALUES (5, 'Saga', 'saga', 0, 1, 'all', 1, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let response = app
            .clone()
            .oneshot(post("/api/v1/wanted/comics/5/search"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT, "no indexers");
        // A films-only indexer isn't asked: it's listed with why.
        sqlx::query(
            "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, source_id, added_at)
             VALUES ('Films', 'http://127.0.0.1:9/api', 'k', 1, '[2000]', '[]', '[]', 'prowlarr',
                 1, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (uri, field, id, why) in [
            (
                "/api/v1/wanted/books/4/search",
                "wanted_book_id",
                4,
                "it has no ebook categories",
            ),
            (
                "/api/v1/wanted/comics/5/search",
                "wanted_comic_id",
                5,
                "it has no comics categories",
            ),
        ] {
            let response = app.clone().oneshot(post(uri)).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body[field], id, "{body}");
            assert_eq!(body["indexers"][0]["error"], why, "{body}");
            assert_eq!(body["indexers"][0]["results"], 0);
        }
    }
}
