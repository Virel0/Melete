//! What you've watched over a period, for the stats pages: anime, films or shows, each counted
//! once. Worked out from your viewings (`crate::watch_history`), yours alone. Time counts where
//! a viewing began. A title you may no longer see counts in the totals, but nothing names it or
//! what it's made of.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::year_replay::{Past, Record, Span, Spent, Tally};
use super::{ApiError, bad_request};
use crate::rankings;
use crate::stats::{Clock, Named, Times, day_name, minutes};

pub(super) mod titles;

use titles::Title;

/// The route, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/stats/watching", get(watching))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// One of the stats pages for what's watched. Anime is a series wanted as anime, or anything in
/// an anime library, films too; it counts under neither of the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Anime,
    Movies,
    Shows,
}

/// Unknown fields are refused, so a misspelt `from` isn't all time.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    kind: Kind,
    /// Unix seconds: viewings begun at or after this.
    from: Option<i64>,
    /// Unix seconds: viewings begun before this.
    to: Option<i64>,
    /// The viewer's offset from UTC in minutes.
    #[serde(default)]
    offset_minutes: i64,
    /// Where that changes: `time:offset`, comma-separated, in Unix seconds and minutes.
    offset_changes: Option<String>,
    /// How many of each top list, 1 to 50; 10 when left out.
    limit: Option<usize>,
}

/// One viewing, of a movie or an episode.
#[derive(sqlx::FromRow)]
struct Viewing {
    file_id: i64,
    movie_id: Option<i64>,
    series_id: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
    episode_end: Option<i64>,
    started_at: i64,
    played_ms: i64,
    finished: bool,
    by_hand: bool,
    audio_language: Option<String>,
}

/// What was watched, whichever file it was: a movie, an episode, or a file that's neither known
/// (a series' file without a number).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Watched {
    Movie(i64),
    Episode(i64, i64, i64),
    File(i64),
}

impl Viewing {
    fn title(&self) -> Title {
        match (self.movie_id, self.series_id) {
            (Some(id), _) => Title::Movie(id),
            (None, id) => Title::Series(id.unwrap_or_default()),
        }
    }

    /// What it played: more than one for a file that holds several episodes.
    fn watched(&self) -> Vec<Watched> {
        match (self.movie_id, self.series_id, self.season, self.episode) {
            (Some(id), ..) => vec![Watched::Movie(id)],
            (None, Some(series), Some(season), Some(first)) => {
                super::media::episode_range(first, self.episode_end)
                    .map(|episode| Watched::Episode(series, season, episode))
                    .collect()
            }
            _ => vec![Watched::File(self.file_id)],
        }
    }
}

/// Every viewing of `kind` begun before `to`, oldest first: earlier ones than a period's tell
/// what was seen again in it.
async fn viewings(
    pool: &SqlitePool,
    me: i64,
    kind: Kind,
    to: Option<i64>,
) -> sqlx::Result<Vec<Viewing>> {
    let anime = format!(
        "coalesce(CASE WHEN h.movie_id IS NOT NULL THEN ml.category IS 'anime' ELSE {} END, 0)",
        super::media::anime_sql("s", "sl")
    );
    let of_kind = match kind {
        Kind::Anime => anime,
        Kind::Movies => format!("h.movie_id IS NOT NULL AND NOT {anime}"),
        Kind::Shows => format!("h.movie_id IS NULL AND NOT {anime}"),
    };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.file_id, h.movie_id, h.series_id, h.season, h.episode, h.episode_end,
             h.started_at, h.played_ms, h.finished, h.by_hand, h.audio_language
         FROM watch_history h
         LEFT JOIN movies m ON m.id = h.movie_id
         LEFT JOIN libraries ml ON ml.id = m.library_id
         LEFT JOIN series s ON s.id = h.series_id
         LEFT JOIN libraries sl ON sl.id = s.library_id
         WHERE h.user_id = ?1 AND (?2 IS NULL OR h.started_at < ?2)
             AND (h.movie_id IS NOT NULL OR h.series_id IS NOT NULL) AND {of_kind}
             AND NOT {} AND NOT {}
         ORDER BY h.started_at, h.id",
        crate::left_out::sql(crate::rankings::Kind::Movie, "h.movie_id"),
        crate::left_out::sql(crate::rankings::Kind::Series, "h.series_id"),
    )))
    .bind(me)
    .bind(to)
    .fetch_all(pool)
    .await
}

/// A period's viewings, added up.
#[derive(Default)]
struct Added {
    times: Times,
    /// What was begun, and what was finished, each once.
    started: HashSet<Watched>,
    finished: HashSet<Watched>,
    /// Finished again, having been finished before (in the period or earlier).
    again: HashSet<Watched>,
    titles: HashMap<Title, OfTitle>,
    audio: Named,
    /// Episodes of a series finished on one day, by day.
    runs: BTreeMap<(i64, i64), HashSet<Watched>>,
}

#[derive(Default)]
struct OfTitle {
    ms: i64,
    finished: HashSet<Watched>,
    last_at: i64,
}

fn add_up(viewings: &[Viewing], from: Option<i64>, clock: &Clock) -> Added {
    let mut added = Added::default();
    let mut ever_finished = HashSet::new();
    for v in viewings {
        let watched = v.watched();
        if from.is_some_and(|from| v.started_at < from) {
            if v.finished {
                ever_finished.extend(watched);
            }
            continue;
        }
        added.times.add(clock, v.started_at, v.played_ms);
        if let Some(language) = &v.audio_language {
            added.audio.add(language, v.played_ms);
        }
        added.started.extend(&watched);
        let title = added.titles.entry(v.title()).or_default();
        title.ms += v.played_ms;
        title.last_at = v.started_at;
        if !v.finished {
            continue;
        }
        title.finished.extend(&watched);
        // Marked by hand, it was watched, but not then.
        if !v.by_hand {
            let seen_before = watched.iter().filter(|w| ever_finished.contains(*w));
            added.again.extend(seen_before);
            if let Some(series) = v.series_id {
                let day = (clock.day(v.started_at), series);
                added.runs.entry(day).or_default().extend(&watched);
            }
        }
        ever_finished.extend(&watched);
        added.finished.extend(watched);
    }
    added
}

/// Everything `me` watched of `kind`, and how much of it in each of `spans`.
pub(super) async fn past(
    pool: &SqlitePool,
    me: i64,
    kind: Kind,
    spans: [Span; 2],
    clock: &Clock,
) -> sqlx::Result<Past> {
    let all = viewings(pool, me, kind, None).await?;
    let timed = all.iter().filter(|v| v.played_ms > 0);
    Ok(Past::of(timed.map(|v| v.started_at), clock, || {
        spans.map(|(from, to)| {
            let until = all.partition_point(|v| v.started_at < to);
            tally(add_up(&all[..until], Some(from), clock))
        })
    }))
}

fn tally(added: Added) -> Tally {
    let id = |title: Title| match title {
        Title::Movie(id) => (rankings::Kind::Movie, id),
        Title::Series(id) => (rankings::Kind::Series, id),
    };
    let runs = added.runs.iter().map(|((day, series), episodes)| Record {
        title: id(Title::Series(*series)),
        day: *day,
        amount: episodes.len() as i64,
    });
    Tally {
        records: runs.collect(),
        finished: added.finished.len(),
        spent: added
            .titles
            .iter()
            .map(|(title, of)| Spent {
                title: id(*title),
                ms: of.ms,
                finished: of.finished.len(),
                last_at: of.last_at,
            })
            .collect(),
        times: added.times,
    }
}

/// What a stats question asks about, checked: when, on whose clock, and how long its lists are.
pub(super) struct Period {
    /// Milliseconds since the epoch.
    pub(super) from: Option<i64>,
    pub(super) to: Option<i64>,
    pub(super) clock: Clock,
    pub(super) limit: usize,
}

impl Period {
    /// `times` in Unix seconds; `offsets` as [`Clock::parse`] takes them.
    pub(super) fn of(
        (from, to): (Option<i64>, Option<i64>),
        (offset, changes): (i64, Option<&str>),
        limit: Option<usize>,
    ) -> Result<Period, ApiError> {
        let limit = limit.unwrap_or(10);
        if !(1..=50).contains(&limit) {
            return Err(bad_request("limit must be from 1 to 50"));
        }
        if let (Some(from), Some(to)) = (from, to)
            && to <= from
        {
            return Err(bad_request("to must be after from"));
        }
        let clock = Clock::parse(offset, changes).ok_or_else(|| {
            bad_request("offsets are minutes from UTC, -840 to 840, in order of time")
        })?;
        let ms = |t: Option<i64>| t.map(|t| t.saturating_mul(1000));
        Ok(Period {
            from: ms(from),
            to: ms(to),
            clock,
            limit,
        })
    }
}

async fn watching(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, ApiError> {
    let period = Period::of(
        (asked.from, asked.to),
        (asked.offset_minutes, asked.offset_changes.as_deref()),
        asked.limit,
    )?;
    let limit = period.limit;
    let viewings = viewings(&pool, current.user.id, asked.kind, period.to).await?;
    let added = add_up(&viewings, period.from, &period.clock);
    let known = titles::known(&pool, &current.access, added.titles.keys()).await?;
    let breakdown = titles::breakdown(&pool, &added.titles, &known, limit).await?;
    Ok(Json(json!({
        "minutes": added.times.minutes(),
        "titles": added.titles.len(),
        "started": added.started.len(),
        "finished": added.finished.len(),
        "again": added.again.len(),
        "days": added.times.days(),
        "months": added.times.months(),
        "week": added.times.week(),
        "busiest_day": added.times.busiest(),
        "longest_run": longest_run(&added, &known),
        "top_titles": top_titles(&added, &known, limit),
        "genres": breakdown.genres,
        "studios": breakdown.studios,
        "directors": breakdown.directors,
        "cast": breakdown.cast,
        "decades": breakdown.decades,
        "audio": added.audio.top(limit),
    })))
}

/// The titles with the most time, the latest watched first in a tie. One only marked watched by
/// hand has none, so it isn't among them.
fn top_titles(added: &Added, known: &HashMap<Title, titles::Known>, limit: usize) -> Vec<Value> {
    let mut all: Vec<(&titles::Known, &OfTitle)> = added
        .titles
        .iter()
        .filter(|(_, t)| t.ms > 0)
        .filter_map(|(title, of)| Some((known.get(title)?, of)))
        .collect();
    all.sort_by_key(|(k, of)| std::cmp::Reverse((of.ms, of.last_at, k.id)));
    all.truncate(limit);
    all.into_iter()
        .map(|(known, of)| {
            json!({
                "title": known.json(),
                "minutes": minutes(of.ms),
                "finished": of.finished.len(),
            })
        })
        .collect()
}

/// The most episodes of one series finished in a day, two or more, the latest of a tie.
fn longest_run(added: &Added, known: &HashMap<Title, titles::Known>) -> Option<Value> {
    let (day, title, episodes) = added
        .runs
        .iter()
        .filter_map(|((day, series), e)| Some((*day, known.get(&Title::Series(*series))?, e.len())))
        .filter(|(_, _, episodes)| *episodes > 1)
        .max_by_key(|(day, title, episodes)| (*episodes, *day, title.id))?;
    Some(json!({ "date": day_name(day), "episodes": episodes, "title": title.json() }))
}

#[cfg(test)]
mod tests;
