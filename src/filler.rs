//! Which episodes of long anime are filler: FillerLists' open dataset, shipped in
//! `data/fillerlists/` exactly as downloaded and compiled in. It is FillerLists' data under its
//! own licence (CC BY-SA 4.0), apart from Melete's code, and a weekly workflow offers a newer
//! copy as a pull request. Nothing is fetched while Melete runs.
//!
//! FillerLists numbers a show's episodes from the first, in broadcast order. Here that number
//! is matched to TMDB's own order counted the same way (seasons in order, specials left out),
//! and a mark is kept only when both air dates are known and agree, so a series TMDB numbers differently
//! gets no marks rather than wrong ones. Marks are keyed by TMDB's episode id, so they hold
//! whichever episode order the series follows. An episode without a mark counts as story.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

const SHOWS: &str = include_str!("../data/fillerlists/shows.json");
const EPISODES: &str = include_str!("../data/fillerlists/all.csv");

static DATA: LazyLock<Dataset> = LazyLock::new(|| {
    read(SHOWS, EPISODES).expect("the shipped FillerLists data reads, as its test checks")
});

/// How many days apart FillerLists' and TMDB's air dates may be for one episode: a time zone
/// or a late listing moves it a day or two, while a weekly show's neighbours are a week apart.
const SAME_EPISODE_DAYS: i64 = 3;

/// What FillerLists says an episode is. "Mixed" and "anime-canon" episodes are story.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Filler,
    Mixed,
    AnimeCanon,
    Canon,
}

impl Mark {
    /// The mark as FillerLists and the API name it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filler => "filler",
            Self::Mixed => "mixed",
            Self::AnimeCanon => "anime-canon",
            Self::Canon => "canon",
        }
    }
}

/// A label from the data: a mark, or None for "unknown" (its sources disagree); Err for any
/// other, which the data's test catches before a newer copy is taken.
fn label(text: &str) -> Result<Option<Mark>, String> {
    Ok(Some(match text {
        "filler" => Mark::Filler,
        "mixed" => Mark::Mixed,
        "anime-canon" => Mark::AnimeCanon,
        "canon" => Mark::Canon,
        "unknown" => return Ok(None),
        other => return Err(format!("an episode is labelled {other:?}")),
    }))
}

#[derive(Deserialize)]
struct Index {
    url: String,
    licence: Licence,
    credit: String,
    updated: String,
    shows: Vec<IndexShow>,
}

#[derive(Deserialize)]
struct Licence {
    name: String,
    url: String,
}

#[derive(Deserialize)]
struct IndexShow {
    show: String,
    ids: Ids,
}

#[derive(Deserialize)]
struct Ids {
    tmdb: Option<i64>,
}

/// One episode as FillerLists lists it; both None where it skips a number.
#[derive(Debug, Default, Clone, Copy)]
struct Listed {
    mark: Option<Mark>,
    /// Its air date, as a day since 1970.
    aired: Option<i64>,
}

/// The dataset as read: where it's from, and each show's episodes from the first.
pub(crate) struct Dataset {
    index: Index,
    /// By the show's TMDB id; a show without one isn't kept.
    shows: HashMap<i64, Vec<Listed>>,
}

/// Reads FillerLists' `shows.json` and `all.csv`, or says what in them isn't as expected.
pub(crate) fn read(shows: &str, episodes: &str) -> Result<Dataset, String> {
    let index: Index = serde_json::from_str(shows).map_err(|e| format!("shows.json: {e}"))?;
    let tmdb: HashMap<&str, i64> = index
        .shows
        .iter()
        .filter_map(|s| Some((s.show.as_str(), s.ids.tmdb?)))
        .collect();
    // Two shows on one TMDB id, or one episode twice, would mix their marks.
    let ids: HashSet<i64> = tmdb.values().copied().collect();
    if ids.len() < tmdb.len() {
        return Err("shows.json gives two shows one TMDB id".into());
    }
    let mut seen = HashSet::new();
    let mut rows = crate::playlist_import::rows(episodes).into_iter();
    let head = rows.next().ok_or("all.csv is empty")?;
    let column = |name: &str| {
        head.iter()
            .position(|h| h == name)
            .ok_or_else(|| format!("all.csv has no {name} column"))
    };
    let (show, number, airdate, kind) = (
        column("show")?,
        column("n")?,
        column("airdate")?,
        column("type")?,
    );
    let mut lists: HashMap<i64, Vec<Listed>> = HashMap::new();
    for row in rows.filter(|row| row.iter().any(|f| !f.is_empty())) {
        let field = |i: usize| row.get(i).map_or("", String::as_str);
        let n: usize = field(number)
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("{}: episode number {:?}", field(show), field(number)))?;
        let mark = label(field(kind))?;
        let Some(&id) = tmdb.get(field(show)) else {
            continue;
        };
        if !seen.insert((id, n)) {
            return Err(format!("{}: episode {n} twice", field(show)));
        }
        let list = lists.entry(id).or_default();
        if list.len() < n {
            list.resize(n, Listed::default());
        }
        list[n - 1] = Listed {
            mark,
            aired: day(field(airdate)),
        };
    }
    Ok(Dataset {
        index,
        shows: lists,
    })
}

/// Where a series' filler marks come from, with the credit the data asks for; null when the
/// dataset doesn't have the series.
pub fn source(series_tmdb_id: Option<i64>) -> Value {
    source_in(&DATA, series_tmdb_id)
}

pub(crate) fn source_in(data: &Dataset, series_tmdb_id: Option<i64>) -> Value {
    if !series_tmdb_id.is_some_and(|id| data.shows.contains_key(&id)) {
        return Value::Null;
    }
    let index = &data.index;
    json!({
        "name": "FillerLists",
        "url": index.url,
        "credit": index.credit,
        "licence": { "name": index.licence.name, "url": index.licence.url },
        "updated": index.updated,
    })
}

/// The series' episodes FillerLists marks, by TMDB episode id; empty when it doesn't have the
/// series.
pub async fn marks(pool: &SqlitePool, series_tmdb_id: i64) -> sqlx::Result<HashMap<i64, Mark>> {
    marks_in(&DATA, pool, series_tmdb_id).await
}

pub(crate) async fn marks_in(
    data: &Dataset,
    pool: &SqlitePool,
    series_tmdb_id: i64,
) -> sqlx::Result<HashMap<i64, Mark>> {
    let Some(listed) = data.shows.get(&series_tmdb_id) else {
        return Ok(HashMap::new());
    };
    let episodes: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT tmdb_id, air_date FROM tmdb_episodes
         WHERE series_tmdb_id = ? AND season > 0 ORDER BY season, episode",
    )
    .bind(series_tmdb_id)
    .fetch_all(pool)
    .await?;
    Ok(episodes
        .into_iter()
        .zip(listed)
        .filter_map(|((tmdb_id, aired), listed)| {
            let mark = listed.mark?;
            // A missing date can't show it's the same episode, so its mark is left out.
            let same = matches!(
                (listed.aired, aired.as_deref().and_then(day)),
                (Some(theirs), Some(tmdbs)) if (theirs - tmdbs).abs() <= SAME_EPISODE_DAYS
            );
            same.then_some((tmdb_id, mark))
        })
        .collect())
}

/// The files on disk of each series in `series` (its id in the library, and its TMDB id) that
/// skipping filler passes over: those whose episodes, in the order the series follows, are all
/// marked "filler". A file holding a filler episode and a story one is story, and so is an
/// episode without a mark, so data out of date can only mean filler plays.
pub async fn files(pool: &SqlitePool, series: &[(i64, i64)]) -> sqlx::Result<Vec<i64>> {
    let mut skipped = Vec::new();
    for &(series_id, tmdb_id) in series {
        let filler: HashSet<i64> = marks(pool, tmdb_id)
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
        let on_disk: Vec<(i64, i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, season, episode, episode_end FROM media_files
             WHERE series_id = ? AND season IS NOT NULL AND episode IS NOT NULL
               AND missing_since IS NULL",
        )
        .bind(series_id)
        .fetch_all(pool)
        .await?;
        // Stops at a file's first episode that isn't filler, so a bad range costs nothing.
        skipped.extend(on_disk.into_iter().filter_map(|(id, season, first, last)| {
            (first..=last.unwrap_or(first))
                .all(|n| episodes.contains(&(season, n)))
                .then_some(id)
        }));
    }
    Ok(skipped)
}

/// YYYY-MM-DD as a day since 1970 (Howard Hinnant's days-from-civil, the inverse of
/// [`crate::follow::date`]); None for anything else.
fn day(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests;
