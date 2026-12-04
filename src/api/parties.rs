//! Watch parties that last (`crate::party`), for everyone who can play video: make a party, list
//! the ones you're in, see one's history and "next up", rename or delete one you made, and open,
//! join or close its session.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_playback};
use super::media::{BACKDROP_SIZE, artwork_url};
use super::playback::require_playable;
use super::watch_parties;
use crate::party::{self, Refused, history};

/// How much of a party's "next up" and history one party's answer carries.
const UP_NEXT_LIMIT: i64 = 10;
const HISTORY_LIMIT: i64 = 100;

/// The party routes.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: std::sync::Arc::default(),
    };
    Router::new()
        .route("/api/v1/parties", get(list).post(create))
        .route(
            "/api/v1/parties/{id}",
            get(show).patch(rename).delete(delete),
        )
        .route("/api/v1/parties/{id}/skip-filler", put(skip_filler))
        .route(
            "/api/v1/parties/{id}/session",
            post(sessions::open).delete(sessions::close),
        )
        .route("/api/v1/parties/{id}/session/join", post(sessions::join))
        .route_layer(middleware::from_fn_with_state(auth, require_playback))
        // Opening, joining or closing a session changes a watch party.
        .layer(middleware::from_fn(watch_parties::wake_streams))
        .with_state(pool)
}

fn refused(refused: Refused) -> ApiError {
    match refused {
        Refused::NotFound => ApiError::new(StatusCode::NOT_FOUND, "no such watch party"),
        Refused::NotOwner => ApiError::new(
            StatusCode::FORBIDDEN,
            "only whoever made the party renames or deletes it",
        ),
        Refused::Invalid(why) => ApiError::new(StatusCode::BAD_REQUEST, why),
    }
}

fn entry_json(e: history::Entry) -> Value {
    json!({
        "file_id": e.file_id,
        "kind": e.kind,
        "position_seconds": e.position_seconds,
        "duration_seconds": e.duration_seconds,
        "at": e.at,
        "movie_id": e.movie_id,
        "series_id": e.series_id,
        "season": e.season,
        "episode": e.episode,
        "title": e.title,
        "year": e.year,
        "episode_name": e.episode_name,
        "poster": artwork_url("w342", e.poster_path),
        "still": artwork_url("w300", e.still_path),
        "backdrop": artwork_url(BACKDROP_SIZE, e.backdrop_path),
    })
}

/// A party as its list shows it: who's in it, and where it picks up.
async fn party_json(
    pool: &SqlitePool,
    current: &CurrentUser,
    p: party::Party,
) -> Result<Value, ApiError> {
    let pictures = crate::avatars::urls(pool).await?;
    let people = party::people(pool, p.id).await?;
    let place = history::up_next(pool, p.id, &current.access, 1)
        .await?
        .into_iter()
        .next()
        .map(entry_json);
    let session = crate::party::sessions::of(pool, p.id)
        .await?
        .map(|s| json!({ "id": s.id, "code": s.code, "file_id": s.file_id, "devices": s.devices }));
    Ok(json!({
        "id": p.id,
        "name": p.name,
        "owner": p.owner,
        "you_made_it": p.owner_user_id == current.user.id,
        "created_at": p.created_at,
        "updated_at": p.updated_at,
        "last_watched_at": p.last_watched_at,
        "skip_filler": p.skip_filler,
        "people": people.into_iter().map(|(id, username)| json!({
            "username": username, "avatar_url": pictures.get(&id),
        })).collect::<Vec<_>>(),
        "place": place,
        "session": session,
    }))
}

/// One party with its "next up" and history.
async fn answer(pool: &SqlitePool, current: &CurrentUser, id: i64) -> Result<Value, ApiError> {
    let p = party::one(pool, current.user.id, id)
        .await?
        .ok_or_else(|| refused(Refused::NotFound))?;
    let mut answer = party_json(pool, current, p).await?;
    let up_next = history::up_next(pool, id, &current.access, UP_NEXT_LIMIT).await?;
    let watched = history::watched(pool, id, &current.access, HISTORY_LIMIT).await?;
    answer["up_next"] = up_next.into_iter().map(entry_json).collect();
    answer["history"] = watched.into_iter().map(entry_json).collect();
    Ok(answer)
}

/// The parties you're in.
async fn list(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let mut parties = Vec::new();
    for p in party::list(&pool, current.user.id).await? {
        parties.push(party_json(&pool, &current, p).await?);
    }
    Ok(Json(parties))
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

/// Makes a party, listed for you.
async fn create(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<NameBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let id = party::create(&pool, current.user.id, &body.name)
        .await?
        .map_err(refused)?;
    Ok((
        StatusCode::CREATED,
        Json(answer(&pool, &current, id).await?),
    ))
}

/// One party you're in, with its history.
async fn show(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(answer(&pool, &current, id).await?))
}

/// Renames a party you made.
async fn rename(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<NameBody>,
) -> Result<Json<Value>, ApiError> {
    party::rename(&pool, current.user.id, id, &body.name)
        .await?
        .map_err(refused)?;
    Ok(Json(answer(&pool, &current, id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkipFillerBody {
    skip_filler: bool,
}

/// Turns "Skip filler" on or off for a party you made: its "next up" passes over filler.
async fn skip_filler(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<SkipFillerBody>,
) -> Result<Json<Value>, ApiError> {
    party::set_skip_filler(&pool, current.user.id, id, body.skip_filler)
        .await?
        .map_err(|why| match why {
            Refused::NotOwner => ApiError::new(
                StatusCode::FORBIDDEN,
                "only whoever made the party turns Skip filler on or off",
            ),
            other => refused(other),
        })?;
    Ok(Json(answer(&pool, &current, id).await?))
}

/// Deletes a party you made, and its history; everyone's own stays.
async fn delete(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    party::delete(&pool, current.user.id, id)
        .await?
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

mod sessions;
#[cfg(test)]
mod tests;
