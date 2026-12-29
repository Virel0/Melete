//! What the music stats page shows beyond Replay (`super::music_replay`): when you listen, your
//! genres, and the artists you first played in a period. Worked out from your play history,
//! yours alone. As Replay does, time counts every listen, skips too, and a play is a listen
//! that reached the end or most of it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};
use super::music::artists_by_id;
use super::music_replay::IS_PLAY;
use super::watch_stats::Period;
use super::year_replay::{Past, Span, Spent, Tally};
use crate::access::Access;
use crate::rankings::Kind;
use crate::stats::{Clock, Named, Times, day_name};

mod age;

pub(super) use age::listening_age;

/// The route, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/stats/listening", get(listening))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// Unknown fields are refused, so a misspelt `from` isn't all time.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// Unix seconds: listens started at or after this.
    from: Option<i64>,
    /// Unix seconds: listens started before this.
    to: Option<i64>,
    /// The listener's offset from UTC in minutes.
    #[serde(default)]
    offset_minutes: i64,
    /// Where that changes: `time:offset`, comma-separated, in Unix seconds and minutes.
    offset_changes: Option<String>,
    /// How many of each top list, 1 to 50; 10 when left out.
    limit: Option<usize>,
}

#[derive(sqlx::FromRow)]
struct Listen {
    started_at: i64,
    listened_ms: i64,
    play: bool,
    track_id: Option<i64>,
}

/// Every listen started before `to`, oldest first: earlier ones than a period's tell which
/// artists were new in it.
async fn listens(pool: &SqlitePool, me: i64, to: Option<i64>) -> sqlx::Result<Vec<Listen>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.started_at, coalesce(p.position_ms, 0) AS listened_ms, {IS_PLAY} AS play,
             t.id AS track_id
         FROM music_plays p LEFT JOIN music_tracks t ON t.id = p.track_id
         WHERE p.user_id = ?1 AND (?2 IS NULL OR p.started_at < ?2)
         ORDER BY p.started_at, p.id"
    )))
    .bind(me)
    .bind(to)
    .fetch_all(pool)
    .await
}

/// A track that was listened to.
#[derive(sqlx::FromRow)]
struct Track {
    id: i64,
    genres: String,
    album_id: Option<i64>,
    /// Its first credited artist, as they are now when two were joined.
    artist: Option<i64>,
    /// Whether this person may see it.
    seen: bool,
}

async fn tracks(pool: &SqlitePool, access: &Access, me: i64) -> sqlx::Result<HashMap<i64, Track>> {
    let rows: Vec<Track> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT t.id, t.genres, t.album_id, coalesce(a.merged_into, a.id) AS artist, {} AS seen
         FROM music_tracks t
         LEFT JOIN music_track_artists ta ON ta.track_id = t.id AND ta.position = 0
         LEFT JOIN music_artists a ON a.id = ta.artist_id
         WHERE t.id IN (SELECT track_id FROM music_plays WHERE user_id = ?)",
        access.track_sql("t")
    )))
    .bind(me)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|t| (t.id, t)).collect())
}

/// An artist first played in the period.
#[derive(Clone, Copy)]
struct New {
    first_at: i64,
    plays: i64,
}

#[derive(Default)]
struct Added {
    times: Times,
    plays: i64,
    genres: Named,
    new_artists: HashMap<i64, New>,
}

fn add_up(
    listens: &[Listen],
    tracks: &HashMap<i64, Track>,
    from: Option<i64>,
    clock: &Clock,
) -> Added {
    let mut added = Added::default();
    let mut known_artists = HashSet::new();
    for listen in listens {
        let track = listen.track_id.and_then(|id| tracks.get(&id));
        let artist = track.and_then(|t| t.artist).filter(|_| listen.play);
        if from.is_some_and(|from| listen.started_at < from) {
            known_artists.extend(artist);
            continue;
        }
        added
            .times
            .add(clock, listen.started_at, listen.listened_ms);
        added.plays += i64::from(listen.play);
        if let Some(track) = track.filter(|t| t.seen) {
            let genres: HashSet<String> = serde_json::from_str(&track.genres).unwrap_or_default();
            for genre in genres {
                added.genres.add(&genre, listen.listened_ms);
            }
        }
        if let Some(artist) = artist.filter(|a| !known_artists.contains(a)) {
            let new = added.new_artists.entry(artist).or_insert(New {
                first_at: listen.started_at,
                plays: 0,
            });
            new.plays += 1;
        }
    }
    added
}

/// Everything `me` listened to, and how much of it in each of `spans`. An album's plays are
/// what's finished of it.
pub(super) async fn past(
    pool: &SqlitePool,
    access: &Access,
    me: i64,
    spans: [Span; 2],
    clock: &Clock,
) -> sqlx::Result<Past> {
    let all = listens(pool, me, None).await?;
    let tracks = tracks(pool, access, me).await?;
    let timed = all.iter().filter(|l| l.listened_ms > 0);
    Ok(Past::of(timed.map(|l| l.started_at), clock, || {
        spans.map(|(from, to)| {
            let until = all.partition_point(|l| l.started_at < to);
            tally(&all[..until], &tracks, from, clock)
        })
    }))
}

fn tally(listens: &[Listen], tracks: &HashMap<i64, Track>, from: i64, clock: &Clock) -> Tally {
    let added = add_up(listens, tracks, Some(from), clock);
    let mut spent = HashMap::<i64, Spent>::new();
    for listen in &listens[listens.partition_point(|l| l.started_at < from)..] {
        let track = listen.track_id.and_then(|id| tracks.get(&id));
        let Some(album) = track.and_then(|t| t.album_id) else {
            continue;
        };
        let one = spent.entry(album).or_insert(Spent {
            title: (Kind::Album, album),
            ms: 0,
            finished: 0,
            last_at: 0,
        });
        one.ms += listen.listened_ms;
        one.finished += usize::from(listen.play);
        one.last_at = listen.started_at;
    }
    Tally {
        records: Vec::new(),
        finished: usize::try_from(added.plays).unwrap_or(0),
        spent: spent.into_values().collect(),
        times: added.times,
    }
}

async fn listening(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, ApiError> {
    let period = Period::of(
        (asked.from, asked.to),
        (asked.offset_minutes, asked.offset_changes.as_deref()),
        asked.limit,
    )?;
    let me = current.user.id;
    let listens = listens(&pool, me, period.to).await?;
    let tracks = tracks(&pool, &current.access, me).await?;
    let added = add_up(&listens, &tracks, period.from, &period.clock);
    let date = |at: i64| day_name(period.clock.day(at));
    let artists: Vec<i64> = added.new_artists.keys().copied().collect();
    let shown = artists_by_id(&pool, &current.access, &artists).await?;
    let mut new: Vec<(i64, New)> = added.new_artists.iter().map(|(id, n)| (*id, *n)).collect();
    new.retain(|(id, _)| shown.contains_key(id));
    new.sort_by_key(|(id, n)| (std::cmp::Reverse(n.plays), n.first_at, *id));
    new.truncate(period.limit);
    // The age is as of the period's own year, or this one while it's going.
    let now = crate::db::unix_now() * 1000;
    let year = period.clock.year(
        period
            .to
            .map_or(now, |to| to.saturating_sub(1).clamp(0, now)),
    );
    let span = (period.from, period.to);
    let age = listening_age(&pool, &current.access, me, span, year).await?;
    Ok(Json(json!({
        "minutes": added.times.minutes(),
        "plays": added.plays,
        "since": listens.first().map(|l| date(l.started_at)),
        "days": added.times.days(),
        "months": added.times.months(),
        "week": added.times.week(),
        "busiest_day": added.times.busiest(),
        "genres": added.genres.top(period.limit),
        "new_artists": added.new_artists.len(),
        "top_new_artists": new.iter().filter_map(|(id, n)| Some(json!({
            "artist": shown.get(id)?,
            "plays": n.plays,
            "first_played": date(n.first_at),
        }))).collect::<Vec<_>>(),
        "listening_age": age,
    })))
}

#[cfg(test)]
mod tests;
