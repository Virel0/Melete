//! "Skip filler": each user's own switch, per series, off until they turn it on. While it's on,
//! Next Up offers the series' next episode that isn't filler, and the web player's next episode
//! (worked out from the season's episodes and this switch) goes to it too.
//!
//! Only an episode the series' filler data marks "filler" is passed over. Mixed, anime-canon and
//! canon episodes are story, and so is an episode the data has no mark for, whether its sources
//! disagree or the shipped copy is older than the episode: data out of date can only mean a
//! filler episode plays, never that a story episode is skipped. Filler episodes stay listed and
//! playable; the switch changes only what comes next.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};
use crate::db::unix_now;
use crate::filler::Mark;

/// The switch's route, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/skip-filler/series/{id}", get(show).put(change))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// The series, when it's in the library and the user may see it.
async fn seen(pool: &SqlitePool, current: &CurrentUser, id: i64) -> Result<(), ApiError> {
    let present: Option<i64> =
        sqlx::query_scalar("SELECT id FROM series WHERE id = ? AND missing_since IS NULL")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    if present.is_none() || !current.access.sees_series(pool, id).await? {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such series"));
    }
    Ok(())
}

/// Whether the user skips filler in the series.
async fn skipping(pool: &SqlitePool, user_id: i64, series_id: i64) -> sqlx::Result<bool> {
    let on: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM filler_skips WHERE user_id = ? AND series_id = ?")
            .bind(user_id)
            .bind(series_id)
            .fetch_optional(pool)
            .await?;
    Ok(on.is_some())
}

fn state(on: bool) -> Json<Value> {
    Json(json!({ "skip_filler": on }))
}

async fn show(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    seen(&pool, &current, id).await?;
    Ok(state(skipping(&pool, current.user.id, id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    skip_filler: bool,
}

/// Turns the switch on or off for the user alone; turning it to what it is changes nothing.
async fn change(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<Change>,
) -> Result<Json<Value>, ApiError> {
    seen(&pool, &current, id).await?;
    if body.skip_filler {
        sqlx::query(
            "INSERT INTO filler_skips (user_id, series_id, turned_on_at) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(current.user.id)
        .bind(id)
        .bind(unix_now())
        .execute(&pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM filler_skips WHERE user_id = ? AND series_id = ?")
            .bind(current.user.id)
            .bind(id)
            .execute(&pool)
            .await?;
    }
    Ok(state(body.skip_filler))
}

/// The files Next Up passes over for the user: in each series they skip filler in, every file
/// whose episodes (all of them, for a file holding several) the series' filler data marks as
/// filler, in the episode order the series follows.
pub(super) async fn skipped_files(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<i64>> {
    let series: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT s.id, s.match_tmdb_id FROM filler_skips k JOIN series s ON s.id = k.series_id
         WHERE k.user_id = ? AND s.match_tmdb_id IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mut skipped = Vec::new();
    for (series_id, tmdb_id) in series {
        let filler: HashSet<i64> = crate::filler::marks(pool, tmdb_id)
            .await?
            .into_iter()
            .filter_map(|(episode, mark)| (mark == Mark::Filler).then_some(episode))
            .collect();
        if filler.is_empty() {
            continue;
        }
        let numbered: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT season, episode, tmdb_id FROM episodes_in_order WHERE series_tmdb_id = ?",
        )
        .bind(tmdb_id)
        .fetch_all(pool)
        .await?;
        let episodes: HashSet<(i64, i64)> = numbered
            .into_iter()
            .filter(|(_, _, id)| filler.contains(id))
            .map(|(season, episode, _)| (season, episode))
            .collect();
        let files: Vec<(i64, i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, season, episode, episode_end FROM media_files
             WHERE series_id = ? AND season IS NOT NULL AND episode IS NOT NULL
               AND missing_since IS NULL",
        )
        .bind(series_id)
        .fetch_all(pool)
        .await?;
        // Stops at a file's first episode that isn't filler, so a bad range costs nothing.
        skipped.extend(files.into_iter().filter_map(|(id, season, first, last)| {
            (first..=last.unwrap_or(first))
                .all(|n| episodes.contains(&(season, n)))
                .then_some(id)
        }));
    }
    Ok(skipped)
}

#[cfg(test)]
mod tests;
