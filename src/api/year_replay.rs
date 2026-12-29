//! A person's year, as a story of cards: what every app's Replay shows, one for each app's part
//! and one with everything together. The figures and the order of the cards are worked out here,
//! so each app tells the same story in its own look. Made from the same history as the stats
//! pages, yours alone. A card without enough behind it is left out.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::auth::{AppState, CurrentUser, require_user};
use super::{ApiError, bad_request, listening_stats, music_replay, reading_stats, watch_stats};
use crate::rankings::{Feeling, List, Ranking, Title};
use crate::stats::{Clock, Times, day_name};

mod cards;

use cards::{Played, Year};

/// Songs and artists on the music card.
const MOST_PLAYED: i64 = 5;

#[derive(Clone)]
struct ReplayState {
    pool: SqlitePool,
    archive: bool,
}

/// The route, for everyone signed in. `archive`: whether covers come from the Cover Art Archive
/// too.
pub fn routes(pool: SqlitePool, archive: bool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/replay", get(replay))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(ReplayState { pool, archive })
}

/// From when until before when, in milliseconds since the epoch.
pub(super) type Span = (i64, i64);

/// One kind of pastime over one span.
pub(super) struct Tally {
    pub(super) times: Times,
    /// Films, episodes, works or songs finished.
    pub(super) finished: usize,
    pub(super) spent: Vec<Spent>,
    /// What could be the surprise: episodes of a series in one day, or minutes in one sitting.
    pub(super) records: Vec<Record>,
}

/// What a title took.
pub(super) struct Spent {
    pub(super) title: Title,
    pub(super) ms: i64,
    pub(super) finished: usize,
    pub(super) last_at: i64,
}

pub(super) struct Record {
    pub(super) title: Title,
    pub(super) day: i64,
    pub(super) amount: i64,
}

/// All there is of one kind of pastime.
pub(super) struct Past {
    /// When it begins.
    first_at: Option<i64>,
    /// The years with any time in them.
    years: BTreeSet<i64>,
    /// The year asked about, and the one before up to the same day.
    tallies: [Tally; 2],
}

impl Past {
    /// `times`: when each thing with time in it began, oldest first.
    pub(super) fn of(
        times: impl Iterator<Item = i64>,
        clock: &Clock,
        tallies: impl FnOnce() -> [Tally; 2],
    ) -> Past {
        let (mut first_at, mut years) = (None, BTreeSet::new());
        let mut next_year = i64::MIN;
        for at in times {
            first_at.get_or_insert(at);
            if at >= next_year {
                let year = clock.year(at);
                years.insert(year);
                next_year = clock.new_year(year + 1);
            }
        }
        Past {
            first_at,
            years,
            tallies: tallies(),
        }
    }
}

/// Whose story: Mneme's is what's watched, Arche's what's read, Aoide's what's listened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Story {
    Everything,
    Watching,
    Reading,
    Listening,
}

/// A kind of pastime, each counted once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Pastime {
    Anime,
    Movies,
    Shows,
    Books,
    Music,
}

impl Pastime {
    fn list(self) -> List {
        match self {
            Pastime::Anime => List::Anime,
            Pastime::Movies => List::Movies,
            Pastime::Shows => List::Shows,
            Pastime::Books => List::Books,
            Pastime::Music => List::Albums,
        }
    }

    /// Whether the two are kept in one history, which began for both at once.
    fn kept_with(self, other: Pastime) -> bool {
        let watched = |p| matches!(p, Pastime::Anime | Pastime::Movies | Pastime::Shows);
        self == other || (watched(self) && watched(other))
    }
}

impl Story {
    fn pastimes(self) -> &'static [Pastime] {
        use Pastime::{Anime, Books, Movies, Music, Shows};
        match self {
            Story::Everything => &[Anime, Movies, Shows, Books, Music],
            Story::Watching => &[Anime, Movies, Shows],
            Story::Reading => &[Books],
            Story::Listening => &[Music],
        }
    }
}

/// Unknown fields are refused, so a misspelt `story` isn't everything.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    year: i64,
    story: Story,
    /// The viewer's offset from UTC in minutes.
    #[serde(default)]
    offset_minutes: i64,
    /// Where that changes: `time:offset`, comma-separated, in Unix seconds and minutes.
    offset_changes: Option<String>,
}

async fn replay(
    State(state): State<ReplayState>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, ApiError> {
    if !(2000..=2200).contains(&asked.year) {
        return Err(bad_request("year must be from 2000 to 2200"));
    }
    let clock =
        Clock::parse(asked.offset_minutes, asked.offset_changes.as_deref()).ok_or_else(|| {
            bad_request("offsets are minutes from UTC, -840 to 840, in order of time")
        })?;
    let now = crate::db::unix_now() * 1000;
    let (from, to) = (clock.new_year(asked.year), clock.new_year(asked.year + 1));
    let before = clock.new_year(asked.year - 1);
    let over = to <= now;
    let spans = [(from, to), (before, same_day((before, from, to), now))];
    let mut pasts = Vec::new();
    for pastime in asked.story.pastimes() {
        let past = past(&state.pool, &current, *pastime, spans, &clock).await?;
        pasts.push((*pastime, past));
    }
    let years: BTreeSet<i64> = pasts.iter().flat_map(|(_, p)| &p.years).copied().collect();
    let mut played = Played::default();
    if asked.story.pastimes().contains(&Pastime::Music) {
        let (pool, access, me) = (&state.pool, &current.access, current.user.id);
        (played.songs, played.artists) =
            music_replay::most_played(pool, access, me, (from, to), MOST_PLAYED).await?;
        let span = (Some(from), Some(to));
        played.age = listening_stats::listening_age(pool, access, me, span, asked.year).await?;
    }
    let year = Year::load(&state, &current, &clock, (from, before), pasts).await?;
    let mut story = year.cards(asked.year, played);
    story.insert("year".into(), json!(asked.year));
    story.insert("story".into(), json!(asked.story));
    story.insert("over".into(), json!(over));
    story.insert("years".into(), json!(years));
    Ok(Json(Value::Object(story)))
}

/// Until when the year before counts, given when it, this one and the next begin: all of it, or
/// up to the same day while this one is still going.
fn same_day((before, from, to): (i64, i64, i64), now: i64) -> i64 {
    if to <= now {
        from
    } else {
        (before + (now - from)).clamp(before, from)
    }
}

async fn past(
    pool: &SqlitePool,
    current: &CurrentUser,
    pastime: Pastime,
    spans: [Span; 2],
    clock: &Clock,
) -> sqlx::Result<Past> {
    use watch_stats::Kind;
    let me = current.user.id;
    let kind = match pastime {
        Pastime::Books => return reading_stats::past(pool, me, spans, clock).await,
        Pastime::Music => {
            return listening_stats::past(pool, &current.access, me, spans, clock).await;
        }
        Pastime::Anime => Kind::Anime,
        Pastime::Movies => Kind::Movies,
        Pastime::Shows => Kind::Shows,
    };
    watch_stats::past(pool, me, kind, spans, clock).await
}

#[cfg(test)]
mod tests;
