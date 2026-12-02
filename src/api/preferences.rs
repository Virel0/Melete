//! A user's playback preferences, kept per user so they follow them to every app: whether the
//! next episode starts by itself, how long the countdown before it lasts, where the Watch home's
//! hero plays its picks' trailers, whether intros and previews are skipped by themselves, and,
//! on a route of its own, what's done about recaps.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request};

/// The shortest and longest countdown before the next episode, in seconds.
const COUNTDOWN: std::ops::RangeInclusive<i64> = 5..=30;

/// Where the Watch home's hero plays its picks' trailers, as kept and given.
const HERO_TRAILERS: [&str; 3] = ["off", "large_screens", "everywhere"];

/// A user's playback preferences, as the API gives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Playback {
    /// The next episode starts by itself when the countdown reaches nothing.
    pub autoplay_next: bool,
    /// How long the countdown lasts.
    pub countdown_seconds: i64,
    /// Where the hero plays trailers: `off`, `large_screens` (not on a phone) or `everywhere`.
    pub hero_trailers: String,
    /// An intro or preview is passed over by itself, once a play; credits never are. Recaps
    /// follow [`Recaps`].
    pub auto_skip: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Playback {
            autoplay_next: true,
            countdown_seconds: 10,
            hero_trailers: "large_screens".into(),
            auto_skip: false,
        }
    }
}

/// The routes, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/playback", get(show).put(change))
        .route(
            "/api/v1/me/playback/recaps",
            get(show_recaps).put(change_recaps),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// A user's preferences; the defaults for one who hasn't set any.
pub async fn playback(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Playback> {
    let row: Option<(bool, i64, String, bool)> = sqlx::query_as(
        "SELECT autoplay_next, countdown_seconds, hero_trailers, auto_skip FROM user_playback
         WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        None => Playback::default(),
        Some((autoplay_next, countdown_seconds, hero_trailers, auto_skip)) => Playback {
            autoplay_next,
            countdown_seconds,
            hero_trailers,
            auto_skip,
        },
    })
}

async fn set_playback(pool: &SqlitePool, user_id: i64, p: &Playback) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO user_playback
             (user_id, autoplay_next, countdown_seconds, hero_trailers, auto_skip, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE SET autoplay_next = excluded.autoplay_next,
             countdown_seconds = excluded.countdown_seconds,
             hero_trailers = excluded.hero_trailers, auto_skip = excluded.auto_skip,
             updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(p.autoplay_next)
    .bind(p.countdown_seconds)
    .bind(&p.hero_trailers)
    .bind(p.auto_skip)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}

async fn show(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Playback>, ApiError> {
    Ok(Json(playback(&pool, current.user.id).await?))
}

/// What a change sends: each field left out keeps its value, so an app that doesn't know a
/// newer preference never resets it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    autoplay_next: Option<bool>,
    countdown_seconds: Option<i64>,
    hero_trailers: Option<String>,
    auto_skip: Option<bool>,
}

async fn change(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<Change>,
) -> Result<Json<Playback>, ApiError> {
    let mut kept = playback(&pool, current.user.id).await?;
    if let Some(on) = body.autoplay_next {
        kept.autoplay_next = on;
    }
    if let Some(on) = body.auto_skip {
        kept.auto_skip = on;
    }
    if let Some(seconds) = body.countdown_seconds {
        if !COUNTDOWN.contains(&seconds) {
            return Err(bad_request(&format!(
                "countdown_seconds is from {} to {}",
                COUNTDOWN.start(),
                COUNTDOWN.end()
            )));
        }
        kept.countdown_seconds = seconds;
    }
    if let Some(where_) = body.hero_trailers {
        if !HERO_TRAILERS.contains(&where_.as_str()) {
            return Err(bad_request(&format!(
                "hero_trailers is one of {}",
                HERO_TRAILERS.join(", ")
            )));
        }
        kept.hero_trailers = where_;
    }
    set_playback(&pool, current.user.id, &kept).await?;
    Ok(Json(kept))
}

/// What the players do about a user's recaps: nothing (`off`), offer Skip recap while one plays
/// (`manual`, the default), or skip it by themselves (`automatic`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recaps {
    /// `off`, `manual` or `automatic`.
    pub recaps: String,
}

/// The ways with recaps, as kept and given.
const RECAPS: [&str; 3] = ["off", "manual", "automatic"];

/// A user's way with recaps; `manual` for one who hasn't set it.
pub async fn recaps(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Recaps> {
    let kept: Option<String> =
        sqlx::query_scalar("SELECT recaps FROM user_playback WHERE user_id = ?")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(Recaps {
        recaps: kept.unwrap_or_else(|| RECAPS[1].into()),
    })
}

async fn show_recaps(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Recaps>, ApiError> {
    Ok(Json(recaps(&pool, current.user.id).await?))
}

async fn change_recaps(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<Recaps>,
) -> Result<Json<Recaps>, ApiError> {
    if !RECAPS.contains(&body.recaps.as_str()) {
        return Err(bad_request(&format!(
            "recaps is one of {}",
            RECAPS.join(", ")
        )));
    }
    sqlx::query(
        "INSERT INTO user_playback (user_id, recaps, updated_at) VALUES (?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE SET recaps = excluded.recaps,
             updated_at = excluded.updated_at",
    )
    .bind(current.user.id)
    .bind(&body.recaps)
    .bind(crate::db::unix_now())
    .execute(&pool)
    .await?;
    Ok(Json(recaps(&pool, current.user.id).await?))
}

#[cfg(test)]
mod tests;
