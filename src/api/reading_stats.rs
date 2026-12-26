//! What you've read and listened to over a period, for the stats pages: books, manga, comics and
//! audiobooks. Worked out from your sittings (`crate::reading_history`), yours alone. As with
//! what's watched (`super::watch_stats`), time counts where a sitting began, and a work you may
//! no longer see counts in the totals but isn't named.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};
use super::watch_stats::Period;
use super::year_replay::{Past, Record, Span, Spent, Tally};
use crate::access::Access;
use crate::rankings::{Kind, Title};
use crate::stats::{Clock, Named, Times, day_name, minutes};

/// How far through a work counts as finished: what's after is mostly notes and adverts.
pub(super) const END: f64 = 0.95;
/// Begun again: a sitting that starts before this far, in a work finished earlier.
const OVER_AGAIN: f64 = 0.5;

/// The route, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/me/stats/reading", get(reading))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// Unknown fields are refused, so a misspelt `from` isn't all time.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// Unix seconds: sittings begun at or after this.
    from: Option<i64>,
    /// Unix seconds: sittings begun before this.
    to: Option<i64>,
    /// The reader's offset from UTC in minutes.
    #[serde(default)]
    offset_minutes: i64,
    /// Where that changes: `time:offset`, comma-separated, in Unix seconds and minutes.
    offset_changes: Option<String>,
    /// How many of each top list, 1 to 50; 10 when left out.
    limit: Option<usize>,
}

/// One sitting with an edition.
#[derive(sqlx::FromRow)]
struct Sitting {
    edition_id: i64,
    work_id: i64,
    started_at: i64,
    read_ms: i64,
    from_progression: f64,
    furthest: f64,
    /// `books`, `manga`, `comics` or `audiobooks`.
    form: String,
    /// A comic's or PDF's pages.
    pages: Option<i64>,
    /// The series its work is in.
    series_id: Option<i64>,
}

impl Sitting {
    /// What a recap names it by, as rankings do: a volume of a manga or comic by its series.
    fn title(&self) -> Title {
        match self.series_id {
            Some(series) if matches!(self.form.as_str(), "manga" | "comics") => {
                (Kind::BookSeries, series)
            }
            _ => (Kind::Book, self.work_id),
        }
    }

    /// Whether it got to the end: past [`END`], or to the last page of a short comic, whose
    /// place is where that page begins.
    fn at_end(&self) -> bool {
        let last_page = self
            .pages
            .filter(|pages| *pages > 1)
            .map_or(1.0, |pages| 1.0 - 1.5 / pages as f64);
        self.furthest >= END.min(last_page)
    }

    /// Pages it moved on by, for an edition that has them.
    fn pages_read(&self) -> f64 {
        let far = (self.furthest - self.from_progression).max(0.0);
        self.pages.map_or(0.0, |pages| far * pages as f64)
    }
}

/// Every sitting begun before `to`, oldest first: earlier ones than a period's tell what was
/// finished before it.
async fn sittings(pool: &SqlitePool, me: i64, to: Option<i64>) -> sqlx::Result<Vec<Sitting>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.edition_id, h.work_id, h.started_at, h.read_ms, h.from_progression, h.furthest,
             CASE WHEN e.duration_seconds IS NOT NULL OR l.kind = 'audiobooks' THEN 'audiobooks'
                  WHEN l.kind = 'comics' AND l.category IS 'manga' THEN 'manga'
                  WHEN l.kind = 'comics' THEN 'comics'
                  ELSE 'books' END AS form,
             e.pages, w.series_id
         FROM reading_history h
         LEFT JOIN book_works w ON w.id = h.work_id
         LEFT JOIN book_editions e ON e.id = h.edition_id
         LEFT JOIN libraries l ON l.id = e.library_id
         WHERE h.user_id = ?1 AND (?2 IS NULL OR h.started_at < ?2) AND NOT {}
         ORDER BY h.started_at, h.id",
        crate::left_out::sql(crate::rankings::Kind::Book, "h.work_id")
    )))
    .bind(me)
    .bind(to)
    .fetch_all(pool)
    .await
}

/// A period's sittings, added up.
#[derive(Default)]
struct Added {
    times: Times,
    sittings: usize,
    pages: f64,
    works: HashMap<i64, OfWork>,
    /// Works finished again, having been finished before (in the period or earlier).
    again: HashSet<i64>,
    forms: BTreeMap<String, OfForm>,
    /// The longest sitting: its time, when it began and the edition.
    longest: Option<(i64, i64, i64)>,
}

#[derive(Default)]
struct OfWork {
    ms: i64,
    finished: bool,
    /// The edition last read.
    edition: i64,
    last_at: i64,
}

#[derive(Default)]
struct OfForm {
    ms: i64,
    works: HashSet<i64>,
    finished: HashSet<i64>,
}

fn add_up(sittings: &[Sitting], from: Option<i64>, clock: &Clock) -> Added {
    let mut added = Added::default();
    // Works finished, and whether they've since been begun again.
    let mut done = HashMap::<i64, bool>::new();
    for s in sittings {
        if let Some(over) = done.get_mut(&s.work_id) {
            *over |= s.from_progression < OVER_AGAIN;
        }
        let before = done.get(&s.work_id).copied();
        // Turning back a page in a finished book doesn't finish it twice.
        let finished = s.at_end() && before != Some(false);
        if finished {
            done.insert(s.work_id, false);
        }
        if from.is_some_and(|from| s.started_at < from) {
            continue;
        }
        added.times.add(clock, s.started_at, s.read_ms);
        added.sittings += 1;
        added.pages += s.pages_read();
        let work = added.works.entry(s.work_id).or_default();
        work.ms += s.read_ms;
        work.finished |= finished;
        (work.edition, work.last_at) = (s.edition_id, s.started_at);
        let form = added.forms.entry(s.form.clone()).or_default();
        form.ms += s.read_ms;
        form.works.insert(s.work_id);
        if finished {
            form.finished.insert(s.work_id);
            if before.is_some() {
                added.again.insert(s.work_id);
            }
        }
        if s.read_ms > 0 {
            added.longest = added
                .longest
                .max(Some((s.read_ms, s.started_at, s.edition_id)));
        }
    }
    added
}

/// Everything `me` read or listened to, and how much of it in each of `spans`.
pub(super) async fn past(
    pool: &SqlitePool,
    me: i64,
    spans: [Span; 2],
    clock: &Clock,
) -> sqlx::Result<Past> {
    let all = sittings(pool, me, None).await?;
    let timed = all.iter().filter(|s| s.read_ms > 0);
    Ok(Past::of(timed.map(|s| s.started_at), clock, || {
        spans.map(|(from, to)| {
            let until = all.partition_point(|s| s.started_at < to);
            tally(&all[..until], from, clock)
        })
    }))
}

fn tally(sittings: &[Sitting], from: i64, clock: &Clock) -> Tally {
    let added = add_up(sittings, Some(from), clock);
    let within = &sittings[sittings.partition_point(|s| s.started_at < from)..];
    let names: HashMap<i64, Title> = within.iter().map(|s| (s.work_id, s.title())).collect();
    let mut spent = HashMap::<Title, Spent>::new();
    for (work, of) in &added.works {
        let title = names.get(work).copied().unwrap_or((Kind::Book, *work));
        let one = spent.entry(title).or_insert(Spent {
            title,
            ms: 0,
            finished: 0,
            last_at: 0,
        });
        one.ms += of.ms;
        one.finished += usize::from(of.finished);
        one.last_at = one.last_at.max(of.last_at);
    }
    let sittings = within.iter().map(|s| Record {
        title: s.title(),
        day: clock.day(s.started_at),
        amount: minutes(s.read_ms),
    });
    Tally {
        records: sittings.collect(),
        finished: added.works.values().filter(|w| w.finished).count(),
        spent: spent.into_values().collect(),
        times: added.times,
    }
}

/// An edition this person may see.
#[derive(sqlx::FromRow)]
struct Known {
    id: i64,
    title: String,
    series: Option<String>,
    series_number: Option<String>,
    subjects: String,
    /// A JSON array of its authors, in order.
    authors: String,
}

impl Known {
    fn authors(&self) -> Vec<String> {
        serde_json::from_str(&self.authors).unwrap_or_default()
    }

    fn json(&self) -> Value {
        json!({
            "edition_id": self.id,
            "title": self.title,
            "series": self.series,
            "number": self.series_number,
            "authors": self.authors(),
        })
    }
}

/// Those of `editions` this person may see, whether or not their files are still there.
async fn known(
    pool: &SqlitePool,
    access: &Access,
    editions: &[i64],
) -> sqlx::Result<HashMap<i64, Known>> {
    let rows: Vec<Known> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.title, s.name AS series, w.series_number, e.subjects,
             (SELECT json_group_array(name) FROM (SELECT p.name
                  FROM book_credits c JOIN book_people p ON p.id = c.person_id
                  WHERE c.edition_id = e.id AND c.role = 'author' ORDER BY c.position))
                 AS authors
         FROM book_editions e
         JOIN book_works w ON w.id = e.work_id
         LEFT JOIN book_series s ON s.id = w.series_id
         WHERE e.id IN (SELECT value FROM json_each(?)) AND {}",
        access.edition_sql("e")
    )))
    .bind(serde_json::to_string(editions).unwrap_or_default())
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|k| (k.id, k)).collect())
}

async fn reading(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, ApiError> {
    let period = Period::of(
        (asked.from, asked.to),
        (asked.offset_minutes, asked.offset_changes.as_deref()),
        asked.limit,
    )?;
    let (clock, limit) = (&period.clock, period.limit);
    let sittings = sittings(&pool, current.user.id, period.to).await?;
    let added = add_up(&sittings, period.from, clock);
    let mut editions: Vec<i64> = added.works.values().map(|w| w.edition).collect();
    editions.extend(added.longest.map(|(_, _, edition)| edition));
    let known = known(&pool, &current.access, &editions).await?;
    let (authors, genres) = made_by_and_about(&added, &known);
    Ok(Json(json!({
        "minutes": added.times.minutes(),
        "sittings": added.sittings,
        "started": added.works.len(),
        "finished": added.works.values().filter(|w| w.finished).count(),
        "again": added.again.len(),
        "pages": added.pages.round() as i64,
        "days": added.times.days(),
        "months": added.times.months(),
        "week": added.times.week(),
        "busiest_day": added.times.busiest(),
        "longest_sitting": added.longest.map(|(ms, at, edition)| json!({
            "date": day_name(clock.day(at)),
            "minutes": minutes(ms),
            "title": known.get(&edition).map(Known::json),
        })),
        "forms": added.forms.iter().map(|(form, of)| json!({
            "form": form,
            "minutes": minutes(of.ms),
            "started": of.works.len(),
            "finished": of.finished.len(),
        })).collect::<Vec<_>>(),
        "top_titles": top_titles(&added, &known, limit),
        "authors": authors.top(limit),
        "genres": genres.top(limit),
    })))
}

/// Time by author and by subject, a work's whole time for each of its own.
fn made_by_and_about(added: &Added, known: &HashMap<i64, Known>) -> (Named, Named) {
    let (mut authors, mut genres) = (Named::default(), Named::default());
    for work in added.works.values() {
        let Some(k) = known.get(&work.edition) else {
            continue;
        };
        // People are one by their folded name (`book_people.key`), so a name is enough here.
        let names: HashSet<String> = k.authors().into_iter().collect();
        for name in names {
            authors.add(&name, work.ms);
        }
        let subjects: HashSet<String> = serde_json::from_str(&k.subjects).unwrap_or_default();
        for subject in subjects {
            genres.add(&subject, work.ms);
        }
    }
    (authors, genres)
}

/// The works with the most time, the latest read first in a tie, each as its edition last read.
fn top_titles(added: &Added, known: &HashMap<i64, Known>, limit: usize) -> Vec<Value> {
    let mut all: Vec<(&Known, &OfWork)> = added
        .works
        .values()
        .filter(|w| w.ms > 0)
        .filter_map(|w| Some((known.get(&w.edition)?, w)))
        .collect();
    all.sort_by_key(|(k, w)| std::cmp::Reverse((w.ms, w.last_at, k.id)));
    all.truncate(limit);
    all.into_iter()
        .map(
            |(k, w)| json!({ "title": k.json(), "minutes": minutes(w.ms), "finished": w.finished }),
        )
        .collect()
}

#[cfg(test)]
mod tests;
