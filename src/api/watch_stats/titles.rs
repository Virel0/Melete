//! What the titles watched are called, and what they're made of.

use super::*;
use crate::access::Access;
use crate::stats::Share;

/// A movie or a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::api) enum Title {
    Movie(i64),
    Series(i64),
}

/// A title this person may see.
#[derive(sqlx::FromRow)]
pub(in crate::api) struct Known {
    pub(super) id: i64,
    series: bool,
    tmdb_id: Option<i64>,
    title: String,
    year: Option<i64>,
    poster_path: Option<String>,
    genres: Option<String>,
    companies: Option<String>,
}

impl Known {
    pub(in crate::api) fn json(&self) -> Value {
        json!({
            "kind": if self.series { "series" } else { "movie" },
            "id": self.id,
            "title": self.title,
            "year": self.year,
            "poster": super::super::media::artwork_url("w342", self.poster_path.clone()),
        })
    }
}

/// Those of `titles` this person may see, whether or not a file of them is still there.
pub(in crate::api) async fn known(
    pool: &SqlitePool,
    access: &Access,
    titles: impl Iterator<Item = &Title>,
) -> sqlx::Result<HashMap<Title, Known>> {
    let (mut movies, mut series) = (Vec::new(), Vec::new());
    for title in titles {
        match title {
            Title::Movie(id) => movies.push(*id),
            Title::Series(id) => series.push(*id),
        }
    }
    let rows: Vec<Known> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT x.id, 0 AS series, t.tmdb_id, coalesce(t.title, x.parsed_title) AS title,
             coalesce(t.year, x.parsed_year) AS year,
             coalesce(x.local_poster_key, t.poster_path) AS poster_path, t.genres, t.companies
         FROM movies x LEFT JOIN tmdb_movies t ON t.tmdb_id = x.match_tmdb_id
         WHERE x.id IN (SELECT value FROM json_each(?1)) AND {}
         UNION ALL
         SELECT x.id, 1, t.tmdb_id, coalesce(t.name, x.parsed_title),
             coalesce(t.year, x.parsed_year),
             coalesce(x.local_poster_key, t.poster_path), t.genres, t.companies
         FROM series x LEFT JOIN tmdb_series t ON t.tmdb_id = x.match_tmdb_id
         WHERE x.id IN (SELECT value FROM json_each(?2)) AND {}",
        access.movie_sql("x"),
        access.series_sql("x")
    )))
    .bind(serde_json::to_string(&movies).unwrap_or_default())
    .bind(serde_json::to_string(&series).unwrap_or_default())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|k| {
            let title = if k.series {
                Title::Series(k.id)
            } else {
                Title::Movie(k.id)
            };
            (title, k)
        })
        .collect())
}

/// Time by what the titles are made of. A title's whole time counts for each of its genres,
/// studios and people, so a list can add up to more than the total.
pub(super) struct Breakdown {
    pub(super) genres: Vec<Share>,
    pub(super) studios: Vec<Share>,
    pub(super) directors: Vec<Share>,
    pub(super) cast: Vec<Share>,
    pub(super) decades: Vec<Decade>,
}

#[derive(serde::Serialize)]
pub(super) struct Decade {
    /// Its first year.
    decade: i64,
    minutes: i64,
}

pub(super) async fn breakdown(
    pool: &SqlitePool,
    watched: &HashMap<Title, OfTitle>,
    known: &HashMap<Title, Known>,
    limit: usize,
) -> sqlx::Result<Breakdown> {
    let (mut genres, mut studios) = (Named::default(), Named::default());
    let mut decades = BTreeMap::<i64, i64>::new();
    // Time by TMDB id: two copies of a title are one.
    let mut by_tmdb = HashMap::<(bool, i64), i64>::new();
    for (title, k) in known {
        let Some(ms) = watched.get(title).map(|of| of.ms).filter(|ms| *ms > 0) else {
            continue;
        };
        for (names, into) in [(&k.genres, &mut genres), (&k.companies, &mut studios)] {
            for name in names_in(names.as_deref()) {
                into.add(&name, ms);
            }
        }
        if let Some(year) = k.year {
            *decades.entry(year - year.rem_euclid(10)).or_default() += ms;
        }
        if let Some(id) = k.tmdb_id {
            *by_tmdb.entry((k.series, id)).or_default() += ms;
        }
    }
    let (directors, cast) = people(pool, &by_tmdb, limit).await?;
    Ok(Breakdown {
        genres: genres.top(limit),
        studios: studios.top(limit),
        directors,
        cast,
        decades: decades
            .into_iter()
            .map(|(decade, ms)| Decade {
                decade,
                minutes: minutes(ms),
            })
            .collect(),
    })
}

/// The different names in a JSON array of them; none when it isn't one.
fn names_in(json: Option<&str>) -> HashSet<String> {
    json.and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default()
}

/// The directors and the top-billed cast with the most time: people by their id, never by name.
async fn people(
    pool: &SqlitePool,
    by_tmdb: &HashMap<(bool, i64), i64>,
    limit: usize,
) -> sqlx::Result<(Vec<Share>, Vec<Share>)> {
    let ids: Vec<Value> = by_tmdb
        .iter()
        .map(|((series, id), ms)| json!([series, id, ms]))
        .collect();
    let ids = serde_json::to_string(&ids).unwrap_or_default();
    let mut lists = Vec::new();
    for role in ["c.role = 'crew' AND c.job = 'Director'", "c.role = 'cast'"] {
        // One person can have two parts in a title, which is still one title's time.
        let rows: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH w AS (SELECT value ->> 0 AS series, value ->> 1 AS id, value ->> 2 AS ms
                        FROM json_each(?1)),
                 parts AS (
                     SELECT DISTINCT c.person_id, w.series, w.id, w.ms FROM w
                     JOIN tmdb_credits c ON c.movie_tmdb_id = w.id
                     WHERE NOT w.series AND {role}
                     UNION
                     SELECT DISTINCT c.person_id, w.series, w.id, w.ms FROM w
                     JOIN tmdb_credits c ON c.series_tmdb_id = w.id
                     WHERE w.series AND {role})
             SELECT p.name, sum(parts.ms) AS ms FROM parts
             JOIN tmdb_people p ON p.id = parts.person_id
             GROUP BY p.id ORDER BY ms DESC, p.name, p.id LIMIT ?2"
        )))
        .bind(&ids)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(pool)
        .await?;
        lists.push(
            rows.into_iter()
                .map(|(name, ms)| Share {
                    name,
                    minutes: minutes(ms),
                })
                .collect(),
        );
    }
    let cast = lists.pop().unwrap_or_default();
    Ok((lists.pop().unwrap_or_default(), cast))
}
