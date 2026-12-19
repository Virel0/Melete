//! What a description asks of titles besides their subject, read with plain rules in English and
//! French: the years ("90s", "the nineties", "after 2010", "entre 1995 et 2000"), a running time ("under two
//! hours", "moins de 90 minutes"), genres as the library names them ("comedies") and people
//! credited in the library ("with Bill Murray"). Local search keeps only the titles that fit,
//! and ranks those by the description as a whole. The years, running times and genres are read
//! by Helicon's shared answers (`helicon_answers::phrase`), as mixes and music search read
//! them; the people, and the library they're looked for in, are read here.
//!
//! A year is read only with a word saying how ("in 1999", "since 2010"), never alone, as many
//! titles have one in their name. Genres are loose (any of those named), as a genre word often
//! describes rather than sorts ("a family drama"); years, running times and people are strict.
//! Running times are a film's: a series has none of its own, so it's never left out for one.

use std::collections::{HashMap, HashSet};

use helicon_answers::phrase::{genres, minutes, years};
use sqlx::SqlitePool;

use crate::ai::TitleKind;
use crate::search::comparable;

/// What a description asks of titles besides their subject.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Filters {
    /// Released in this year or later.
    pub from: Option<i64>,
    /// Released in this year or earlier.
    pub to: Option<i64>,
    /// Running at least this many minutes.
    pub shortest: Option<i64>,
    /// Running at most this many minutes.
    pub longest: Option<i64>,
    /// Of any of these genres, as the library names them.
    pub genres: Vec<String>,
    /// With each of these people: for each name, the TMDB ids of the people of that name.
    pub people: Vec<Vec<i64>>,
}

impl Filters {
    /// Whether it asks nothing.
    pub fn is_empty(&self) -> bool {
        *self == Filters::default()
    }
}

/// Whether `words` (compared, with a space at each end) hold `wanted` as whole words.
fn holds(words: &str, wanted: &str) -> bool {
    !wanted.is_empty() && words.contains(&format!(" {wanted} "))
}

/// The people of `known` (TMDB id and name) that `phrase` names in full, a name of at least two
/// words: for each name, everyone of that name.
pub fn people(phrase: &str, known: &[(i64, String)]) -> Vec<Vec<i64>> {
    let words = format!(" {} ", comparable(phrase));
    let mut named: HashMap<String, Vec<i64>> = HashMap::new();
    for (id, name) in known {
        let name = comparable(name);
        if name.contains(' ') && holds(&words, &name) {
            named.entry(name).or_default().push(*id);
        }
    }
    let mut people: Vec<Vec<i64>> = named.into_values().collect();
    for ids in &mut people {
        ids.sort_unstable();
        ids.dedup();
    }
    people.sort();
    people
}

/// The tables a kind of title is read from: its TMDB table, its library table, and its
/// column in the credits.
fn tables(kind: TitleKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        TitleKind::Movie => ("tmdb_movies", "movies", "movie_tmdb_id"),
        TitleKind::Series => ("tmdb_series", "series", "series_tmdb_id"),
    }
}

/// What `phrase` asks of titles of `kind`, the genres and people as the library has them.
///
/// # Errors
///
/// When the database can't be read.
pub async fn read(pool: &SqlitePool, kind: TitleKind, phrase: &str) -> sqlx::Result<Filters> {
    let (tmdb, library, credited) = tables(kind);
    let genres_json: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT t.genres FROM {tmdb} t
          WHERE EXISTS (SELECT 1 FROM {library} x WHERE x.match_tmdb_id = t.tmdb_id
                          AND x.missing_since IS NULL)"
    )))
    .fetch_all(pool)
    .await?;
    let mut known: Vec<String> = genres_json
        .iter()
        .filter_map(|j| serde_json::from_str::<Vec<String>>(j).ok())
        .flatten()
        .collect();
    known.sort_unstable();
    known.dedup();
    let credits: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT p.id, p.name FROM tmdb_people p
           JOIN tmdb_credits c ON c.person_id = p.id
          WHERE c.{credited} IN (SELECT match_tmdb_id FROM {library} WHERE missing_since IS NULL)"
    )))
    .fetch_all(pool)
    .await?;
    let (from, to) = years(phrase);
    let (shortest, longest) = match kind {
        TitleKind::Movie => minutes(phrase),
        TitleKind::Series => (None, None),
    };
    Ok(Filters {
        from,
        to,
        shortest,
        longest,
        genres: genres(phrase, &known),
        people: people(phrase, &credits),
    })
}

/// The TMDB ids of titles of `kind` that fit `filters`.
///
/// # Errors
///
/// When the database can't be read.
pub async fn fitting(
    pool: &SqlitePool,
    kind: TitleKind,
    filters: &Filters,
) -> sqlx::Result<HashSet<i64>> {
    let (tmdb, _, credited) = tables(kind);
    let runtime = match kind {
        TitleKind::Movie => "t.runtime_minutes",
        TitleKind::Series => "NULL",
    };
    let rows: Vec<(i64, Option<i64>, Option<i64>, String)> = sqlx::query_as(sqlx::AssertSqlSafe(
        format!("SELECT t.tmdb_id, t.year, {runtime}, t.genres FROM {tmdb} t"),
    ))
    .fetch_all(pool)
    .await?;
    let within = |value: Option<i64>, low: Option<i64>, high: Option<i64>| match value {
        Some(v) => low.is_none_or(|l| v >= l) && high.is_none_or(|h| v <= h),
        None => low.is_none() && high.is_none(),
    };
    let mut fit: HashSet<i64> = rows
        .into_iter()
        .filter(|(_, year, runtime, genres)| {
            let named: Vec<String> = serde_json::from_str(genres).unwrap_or_default();
            within(*year, filters.from, filters.to)
                && within(*runtime, filters.shortest, filters.longest)
                && (filters.genres.is_empty() || named.iter().any(|g| filters.genres.contains(g)))
        })
        .map(|(id, ..)| id)
        .collect();
    for ids in &filters.people {
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let with: HashSet<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT DISTINCT {credited} FROM tmdb_credits
              WHERE {credited} IS NOT NULL AND person_id IN ({list})"
        )))
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
        fit.retain(|id| with.contains(id));
    }
    Ok(fit)
}

#[cfg(test)]
mod tests;
