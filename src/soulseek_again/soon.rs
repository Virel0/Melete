//! When wanted songs are searched for next, and how many wait, for the Songs page to say.

use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;

use super::{Again, FIRST_PER_RUN, PER_RUN};
use crate::db::unix_now;

/// How the hourly searches for wanted songs stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Soon {
    /// Whether slskd is set up; without it no song is searched for.
    pub set_up: bool,
    /// Songs Soulseek hasn't answered a search for yet, not in the library or on their way.
    pub first: i64,
    /// Songs it had nothing right for so far, searched for again now and then.
    pub again: i64,
    /// When the next hourly run begins (Unix seconds); null while one is under way, and without
    /// slskd.
    pub next_at: Option<i64>,
    /// Songs of the first kind a run searches for at most.
    pub first_per_run: usize,
    /// Songs of the second kind a run searches for at most.
    pub again_per_run: usize,
    /// Why the latest run couldn't search, when it couldn't.
    pub trouble: Option<String>,
}

/// The next run's time and the latest one's trouble, since Melete started.
#[derive(Default)]
struct Runs {
    next_at: Option<i64>,
    trouble: Option<String>,
}

static RUNS: LazyLock<Mutex<Runs>> = LazyLock::new(Mutex::default);

fn runs() -> std::sync::MutexGuard<'static, Runs> {
    RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The next run begins once `wait` has passed.
pub(super) fn next_in(wait: Duration) {
    let wait = i64::try_from(wait.as_secs()).unwrap_or(i64::MAX);
    runs().next_at = Some(unix_now().saturating_add(wait));
}

/// A run ended.
pub(super) fn ran(outcome: &anyhow::Result<Vec<Again>>) {
    runs().trouble = outcome.as_ref().err().map(|err| format!("{err:#}"));
}

/// How the hourly searches stand now.
pub async fn soon(pool: &SqlitePool) -> anyhow::Result<Soon> {
    let set_up = crate::settings::load(pool).await?.slskd.is_some();
    // Whether each has had an answer; nothing of it here, on its way or fetched.
    let waiting: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT s.id, EXISTS (SELECT 1 FROM searches q WHERE q.wanted_song_id = s.id
                              AND json_extract(q.soulseek, '$.error') IS NULL)
                      OR EXISTS (SELECT 1 FROM soulseek_again a WHERE a.wanted_song_id = s.id)
         FROM wanted_songs s
         WHERE NOT EXISTS (SELECT 1 FROM downloads d
                           WHERE d.wanted_song_id = s.id AND d.state <> 'failed')",
    )
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = waiting.iter().map(|(id, _)| *id).collect();
    let have = crate::aoide::pending::by_name::in_library(pool, &ids).await?;
    let count = |answered: bool| {
        let songs = waiting
            .iter()
            .filter(|(id, had)| *had == answered && !have.contains(id));
        i64::try_from(songs.count()).unwrap_or(i64::MAX)
    };
    let runs = runs();
    let next_at = runs.next_at.filter(|at| set_up && *at > unix_now());
    Ok(Soon {
        set_up,
        first: count(false),
        again: count(true),
        next_at,
        first_per_run: FIRST_PER_RUN,
        again_per_run: PER_RUN,
        trouble: runs.trouble.clone().filter(|_| set_up),
    })
}
