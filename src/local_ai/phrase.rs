//! What a description asks of titles besides their subject, read with plain rules in English and
//! French: the years ("90s", "the nineties", "after 2010", "entre 1995 et 2000"), a running time ("under two
//! hours", "moins de 90 minutes"), genres as the library names them ("comedies") and people
//! credited in the library ("with Bill Murray"). Local search keeps only the titles that fit,
//! and ranks those by the description as a whole.
//!
//! A year is read only with a word saying how ("in 1999", "since 2010"), never alone, as many
//! titles have one in their name. Genres are loose (any of those named), as a genre word often
//! describes rather than sorts ("a family drama"); years, running times and people are strict.
//! Running times are a film's: a series has none of its own, so it's never left out for one.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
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

/// A year from 1900 to 2099.
const YEAR: &str = r"((?:19|20)\d\d)";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("only called with the patterns below, each valid as written")
}

static BETWEEN: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"(?:\b(?:between|from|entre|de)\s+)?\b{YEAR}\s*(?:-|–|\band\b|\bto\b|\bet\b|\bà\b)\s*{YEAR}\b"
    ))
});
static BEFORE: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"\b(?:before|avant)\s+{YEAR}\b")));
static UNTIL: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"(?:\buntil|\bup to|\bjusqu['’]en)\s+{YEAR}\b")));
static AFTER: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"(?:\bafter|\baprès|\bapres)\s+{YEAR}\b")));
static SINCE: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"\b(?:since|depuis)\s+{YEAR}\b")));
static IN: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"\b(?:in|from|of|en|de)\s+{YEAR}\b")));
// A decade: in full ("1990s", "années 1990") with its century, or short ("90s", "'90s",
// "années 90").
static DECADE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?P<century>19|20)(?P<full>\d)0['’]?s\b|(?:^|[^\w'’])['’]?(?P<short>\d)0['’]?s\b|\bann[ée]es\s+(?:(?P<fr_century>19|20)(?P<fr_full>\d)0|(?P<fr_short>\d)0)\b",
    )
});

// A decade in words: "the nineties", "les années quatre-vingt-dix". Not "twenties", which is as
// often someone's age as the 1920s.
static SPELLED: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?P<en>forties|fifties|sixties|seventies|eighties|nineties|noughties)\b|\bann[ée]es\s+(?P<fr>quarante|cinquante|soixante[- ]dix|soixante|quatre[- ]vingts?[- ]dix|quatre[- ]vingts?)\b",
    )
});

/// The first year of a decade read by [`SPELLED`].
fn spelled(c: &regex::Captures) -> Option<i64> {
    if let Some(en) = c.name("en") {
        return Some(match en.as_str() {
            "forties" => 1940,
            "fifties" => 1950,
            "sixties" => 1960,
            "seventies" => 1970,
            "eighties" => 1980,
            "nineties" => 1990,
            _ => 2000,
        });
    }
    let fr: String = c
        .name("fr")?
        .as_str()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    Some(match fr.as_str() {
        "quarante" => 1940,
        "cinquante" => 1950,
        "soixante" => 1960,
        "soixantedix" => 1970,
        "quatrevingtdix" | "quatrevingtsdix" => 1990,
        _ => 1980,
    })
}

/// The first year of a decade read by [`DECADE`]. A short one from 00 to 20 is this century's
/// ("20s" is the 2020s; the 1920s are asked for in full), the rest the last's.
fn decade(c: &regex::Captures) -> Option<i64> {
    let digit = |name: &str| c.name(name)?.as_str().parse::<i64>().ok();
    if let Some(d) = digit("full").or_else(|| digit("fr_full")) {
        let century = digit("century").or_else(|| digit("fr_century"))?;
        return Some(century * 100 + d * 10);
    }
    let d = digit("short").or_else(|| digit("fr_short"))?;
    Some(if d <= 2 { 2000 } else { 1900 } + d * 10)
}

/// The years `phrase` asks for, from and to, each when it says.
pub fn years(phrase: &str) -> (Option<i64>, Option<i64>) {
    let text = phrase.to_lowercase();
    let year = |s: &str| s.parse::<i64>().ok();
    if let Some(c) = BETWEEN.captures(&text) {
        let (a, b) = (year(&c[1]), year(&c[2]));
        if let (Some(a), Some(b)) = (a, b) {
            return (Some(a.min(b)), Some(a.max(b)));
        }
    }
    let first = |re: &Regex| re.captures(&text).and_then(|c| year(&c[1]));
    let from = first(&AFTER).map(|y| y + 1).or_else(|| first(&SINCE));
    let to = first(&BEFORE).map(|y| y - 1).or_else(|| first(&UNTIL));
    if from.is_some() || to.is_some() {
        return (from, to);
    }
    if let Some(y) = first(&IN) {
        return (Some(y), Some(y));
    }
    let decades: Vec<i64> = DECADE
        .captures_iter(&text)
        .filter_map(|c| decade(&c))
        .chain(SPELLED.captures_iter(&text).filter_map(|c| spelled(&c)))
        .collect();
    match (decades.iter().min(), decades.iter().max()) {
        (Some(first), Some(last)) => (Some(*first), Some(last + 9)),
        _ => (None, None),
    }
}

static RUNTIME: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?x)
        (?P<cmp>under|less\ than|shorter\ than|below|at\ most|no\ more\ than|max(?:imum)?|within
           |nothing\ over|not\ over|no\ longer\ than
           |moins\ d['’e]|pas\ plus\ d['’e]|au\ plus
           |over|more\ than|longer\ than|above|at\ least|plus\ d['’e]|au\ moins)
        \s*
        (?P<n>\d+(?:[.,]\d+)?|an?|one|two|three|four|une?|deux|trois|quatre)
        \s*
        (?:h(?P<extra>\d{1,2})|(?P<unit>hours?|hrs?|h|heures?|minutes?|mins?|min|mn))\b
        (?P<half>\s*(?:and\ a\ half|et\ demie))?",
    )
});

/// The running time `phrase` asks for, in minutes: at least, and at most, each when it says.
pub fn minutes(phrase: &str) -> (Option<i64>, Option<i64>) {
    let text = phrase.to_lowercase();
    let (mut shortest, mut longest) = (None, None);
    for c in RUNTIME.captures_iter(&text) {
        let n = match &c["n"] {
            "a" | "an" | "one" | "un" | "une" => 1.0,
            "two" | "deux" => 2.0,
            "three" | "trois" => 3.0,
            "four" | "quatre" => 4.0,
            digits => match digits.replace(',', ".").parse::<f64>() {
                Ok(n) => n,
                Err(_) => continue,
            },
        };
        let extra = c.name("extra");
        let hours = extra.is_some() || c.name("unit").is_some_and(|u| u.as_str().starts_with('h'));
        let mut total = if hours { n * 60.0 } else { n };
        if let Some(extra) = extra {
            total += extra.as_str().parse::<f64>().unwrap_or(0.0);
        }
        if c.name("half").is_some() {
            total += if hours { 30.0 } else { 0.5 };
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a running time asked for is a few hundred minutes"
        )]
        let total = total.round() as i64;
        let cmp = &c["cmp"];
        let at_most = [
            "under",
            "less",
            "shorter",
            "below",
            "at most",
            "no more",
            "max",
            "within",
            "nothing over",
            "not over",
            "no longer",
        ]
        .iter()
        .chain(&["moins", "pas plus", "au plus"])
        .any(|w| cmp.starts_with(w));
        if at_most {
            longest = Some(total);
        } else {
            shortest = Some(total);
        }
    }
    (shortest, longest)
}

/// The ways a genre may be written in a description, compared as titles are: as it's named,
/// in the plural, and a few common other names.
fn forms(genre: &str) -> Vec<String> {
    let named = comparable(genre);
    let mut forms = vec![format!("{named}s")];
    if let Some(stem) = named.strip_suffix('y') {
        forms.push(format!("{stem}ies"));
    }
    let others: &[&str] = match named.as_str() {
        "science fiction" => &["sci fi", "scifi"],
        "sci fi and fantasy" => &["sci fi", "scifi", "science fiction", "fantasy"],
        "animation" => &["animated", "cartoon", "cartoons"],
        "romance" => &["romantic"],
        "action and adventure" => &["action", "adventure", "adventures"],
        "war and politics" => &["war"],
        "documentaire" => &["documentaires"],
        "hip hop" => &["rap", "hiphop"],
        "electronic" => &["electro", "electronique"],
        "classical" => &["classique"],
        _ => &[],
    };
    forms.extend(others.iter().map(|o| (*o).to_owned()));
    forms.push(named);
    forms
}

/// Whether `words` (compared, with a space at each end) hold `wanted` as whole words.
fn holds(words: &str, wanted: &str) -> bool {
    !wanted.is_empty() && words.contains(&format!(" {wanted} "))
}

/// The genres of `known` that `phrase` names.
pub fn genres(phrase: &str, known: &[String]) -> Vec<String> {
    let words = format!(" {} ", comparable(phrase));
    known
        .iter()
        .filter(|g| forms(g).iter().any(|f| holds(&words, f)))
        .cloned()
        .collect()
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
