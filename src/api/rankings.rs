//! The titles you've ranked: your order of anime, films, shows, books and albums, and the
//! questions that find a title's place in it. Yours alone. What you may no longer see keeps
//! its place, but is neither listed nor asked about.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request};
use crate::rankings::{Answer, Feeling, Kind, List, Next, Ranking, Title};
use crate::rankings::{next, put, ranked, remove, score, tier};

pub(super) mod titles;
mod unranked;

/// More answers than any list needs.
const MOST_ANSWERS: usize = 64;

#[derive(Clone)]
struct RankingState {
    pool: SqlitePool,
    archive: bool,
}

/// The routes, for everyone signed in. `archive`: whether covers come from the Cover Art
/// Archive too.
pub fn routes(pool: SqlitePool, archive: bool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/rankings", get(list))
        .route("/api/v1/me/rankings/unranked", get(unranked::unranked))
        .route(
            "/api/v1/me/rankings/{kind}/{id}",
            axum::routing::post(rank).delete(unrank),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(RankingState { pool, archive })
}

/// A list as its owner may see it now, best first, and what each title is.
struct Seen {
    /// Every row, hidden ones too.
    all: Vec<Ranking>,
    titles: HashMap<Title, Value>,
}

impl Seen {
    async fn load(state: &RankingState, current: &CurrentUser, list: List) -> sqlx::Result<Seen> {
        let all = ranked(&state.pool, current.user.id, list).await?;
        let wanted: Vec<Title> = all.iter().map(Ranking::title).collect();
        let titles = titles::known(&state.pool, &current.access, state.archive, &wanted).await?;
        Ok(Seen { all, titles })
    }

    /// Those with `feeling` that may be seen, best first.
    fn with(&self, feeling: Feeling) -> Vec<&Ranking> {
        self.all
            .iter()
            .filter(|r| r.feeling == feeling && self.titles.contains_key(&r.title()))
            .collect()
    }

    /// As the API gives them, places and scores counted among what may be seen.
    fn json(&self) -> Vec<Value> {
        let mut items = Vec::new();
        for feeling in [Feeling::Liked, Feeling::Fine, Feeling::Disliked] {
            let rows = self.with(feeling);
            for (index, row) in rows.iter().enumerate() {
                let score = score(feeling, index, rows.len());
                items.push(json!({
                    "id": row.id,
                    "place": items.len() + 1,
                    "feeling": feeling,
                    "score": score,
                    "tier": tier(score),
                    "ranked_at": row.ranked_at,
                    "title": self.titles.get(&row.title()),
                }));
            }
        }
        items
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    list: List,
}

async fn list(
    State(state): State<RankingState>,
    Extension(current): Extension<CurrentUser>,
    Query(which): Query<Which>,
) -> Result<Json<Value>, ApiError> {
    let items = Seen::load(&state, &current, which.list).await?.json();
    Ok(Json(json!({ "list": which.list, "items": items })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    feeling: Feeling,
    /// Every question answered so far.
    #[serde(default)]
    answers: Vec<Answer>,
}

/// The next question, or the title's place once the answers settle it. Nothing is kept until
/// then, so taking an answer back is sending one fewer.
async fn rank(
    State(state): State<RankingState>,
    Extension(current): Extension<CurrentUser>,
    Path((kind, id)): Path<(Kind, i64)>,
    Json(said): Json<Said>,
) -> Result<Json<Value>, ApiError> {
    let changed = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "the answers don't fit the list as it is now; begin again",
        )
    };
    if said.answers.len() > MOST_ANSWERS {
        return Err(bad_request("too many answers"));
    }
    let title = (kind, id);
    let list = titles::list_of(&state.pool, &current.access, title)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such title"))?;
    let seen = Seen::load(&state, &current, list).await?;
    let mut others = seen.with(said.feeling);
    others.retain(|r| r.title() != title);
    let ids: Vec<i64> = others.iter().map(|r| r.id).collect();
    let at = match next(&ids, &said.answers).ok_or_else(changed)? {
        Next::Place(at) => at,
        Next::Ask { against, left } => {
            let against = others[against];
            return Ok(Json(json!({
                "list": list,
                "ranked": null,
                "question": {
                    "than": against.id,
                    "title": seen.titles.get(&against.title()),
                    "left": left,
                },
            })));
        }
    };
    let place = match at.checked_sub(1) {
        Some(before) => others[before].place + 1,
        None => others.first().map_or(1, |first| first.place),
    };
    let me = current.user.id;
    let mut tx = crate::db::write(&state.pool).await?;
    if ranked(&mut *tx, me, list).await? != seen.all {
        return Err(changed());
    }
    let now = crate::db::unix_now();
    put(&mut tx, me, title, (list, said.feeling, place), now).await?;
    tx.commit().await?;
    let items = Seen::load(&state, &current, list).await?.json();
    let item = items
        .iter()
        .find(|i| i["title"]["kind"] == json!(kind) && i["title"]["id"] == id);
    Ok(Json(
        json!({ "list": list, "ranked": item, "question": null }),
    ))
}

/// Takes a title out of your rankings; one that isn't there is left as it is.
async fn unrank(
    State(state): State<RankingState>,
    Extension(current): Extension<CurrentUser>,
    Path((kind, id)): Path<(Kind, i64)>,
) -> Result<StatusCode, ApiError> {
    remove(&state.pool, current.user.id, (kind, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
