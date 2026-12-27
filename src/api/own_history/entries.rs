//! Your viewings and sittings one by one, newest first, and deleting one. What you may no
//! longer see is listed without its name, so it can still be deleted.

use axum::extract::Path;
use axum::http::StatusCode;

use super::*;
use crate::api::rankings::titles;
use crate::rankings::{Kind, Title};
use crate::stats::minutes;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Page {
    /// Where the page before ended: its `next`.
    before: Option<String>,
    limit: Option<i64>,
}

/// A place between two entries: when the one before it began, in milliseconds, and its id.
#[derive(Clone, Copy)]
struct Place(i64, i64);

impl Page {
    fn read(&self) -> Result<(Place, i64), ApiError> {
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(bad_request("limit is 1 to 200"));
        }
        let place = match self.before.as_deref() {
            None => Some(Place(i64::MAX, i64::MAX)),
            Some(before) => before
                .split_once('-')
                .and_then(|(at, id)| Some(Place(at.parse().ok()?, id.parse().ok()?))),
        };
        let place = place.ok_or_else(|| bad_request("before is the last page's next"))?;
        Ok((place, limit))
    }
}

/// The page's rows, and where the next one starts: one more than `limit` was asked for.
fn cut<T>(mut rows: Vec<T>, limit: i64, place: impl Fn(&T) -> Place) -> (Vec<T>, Option<String>) {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = rows.last().filter(|_| more).map(|row| {
        let Place(at, id) = place(row);
        format!("{at}-{id}")
    });
    (rows, next)
}

/// Those of `titles` this person may see. None is an album, so where covers of those come from
/// doesn't matter.
async fn named(
    pool: &SqlitePool,
    current: &CurrentUser,
    titles: &[Title],
) -> sqlx::Result<std::collections::HashMap<Title, Value>> {
    titles::known(pool, &current.access, false, titles).await
}

#[derive(sqlx::FromRow)]
struct Viewing {
    id: i64,
    movie_id: Option<i64>,
    series_id: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
    episode_end: Option<i64>,
    started_at: i64,
    played_ms: i64,
    finished: bool,
    by_hand: bool,
}

impl Viewing {
    fn title(&self) -> Option<Title> {
        let movie = self.movie_id.map(|id| (Kind::Movie, id));
        movie.or_else(|| self.series_id.map(|id| (Kind::Series, id)))
    }
}

pub(super) async fn viewings(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(page): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    let (Place(at, id), limit) = page.read()?;
    let rows: Vec<Viewing> = sqlx::query_as(
        "SELECT id, movie_id, series_id, season, episode, episode_end, started_at, played_ms,
             finished, by_hand
         FROM watch_history WHERE user_id = ? AND (started_at, id) < (?, ?)
         ORDER BY started_at DESC, id DESC LIMIT ?",
    )
    .bind(current.user.id)
    .bind(at)
    .bind(id)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    let (rows, next) = cut(rows, limit, |r| Place(r.started_at, r.id));
    let wanted: Vec<Title> = rows.iter().filter_map(Viewing::title).collect();
    let known = named(&pool, &current, &wanted).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let title = r.title().and_then(|t| known.get(&t));
            // Its episode tells nothing about a title that isn't named.
            let shown = |n: Option<i64>| title.and(n);
            json!({
                "id": r.id,
                "title": title,
                "season": shown(r.season),
                "episode": shown(r.episode),
                "episode_end": shown(r.episode_end),
                "started_at": r.started_at / 1000,
                "minutes": minutes(r.played_ms),
                "finished": r.finished,
                "by_hand": r.by_hand,
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "next": next })))
}

#[derive(sqlx::FromRow)]
struct Sitting {
    id: i64,
    work_id: i64,
    device: String,
    started_at: i64,
    read_ms: i64,
    from_progression: f64,
    progression: f64,
}

pub(super) async fn sittings(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(page): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    let (Place(at, id), limit) = page.read()?;
    let rows: Vec<Sitting> = sqlx::query_as(
        "SELECT id, work_id, device, started_at, read_ms, from_progression, progression
         FROM reading_history WHERE user_id = ? AND (started_at, id) < (?, ?)
         ORDER BY started_at DESC, id DESC LIMIT ?",
    )
    .bind(current.user.id)
    .bind(at)
    .bind(id)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    let (rows, next) = cut(rows, limit, |r| Place(r.started_at, r.id));
    let wanted: Vec<Title> = rows.iter().map(|r| (Kind::Book, r.work_id)).collect();
    let known = named(&pool, &current, &wanted).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "title": known.get(&(Kind::Book, r.work_id)),
                "device": Some(&r.device).filter(|d| !d.is_empty()),
                "started_at": r.started_at / 1000,
                "minutes": minutes(r.read_ms),
                "from": r.from_progression,
                "to": r.progression,
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "next": next })))
}

pub(super) async fn delete_viewing(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    gone(forget_viewing(&pool, current.user.id, id).await?)
}

pub(super) async fn delete_sitting(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    gone(forget_sitting(&pool, current.user.id, id).await?)
}

/// Another person's entry is no entry.
fn gone(deleted: bool) -> Result<StatusCode, ApiError> {
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(StatusCode::NOT_FOUND, "no such entry"))
    }
}
