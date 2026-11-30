//! The collections the library has titles from, and one collection's films and series, in
//! release order. TMDB's collection of films shows those in the library always, and with
//! `MELETE_DISCOVERY` on the rest too, from TMDB's collection lookup (only the collection's id
//! leaves the server), each marked playable, requested or requestable, with any series an admin
//! added to it. One made in Melete (`crate::collection`) shows the films and series it holds.

use std::collections::HashMap;

use super::*;
use crate::collection::{self, Which};

/// A TMDB collection as the list shows it: its TMDB id, name, own poster, its earliest film's
/// release date and poster in the library, and how many of its films the user may see.
type ListedRow = (i64, String, Option<String>, String, Option<String>, i64);

/// One collection in the list, before it's answered.
struct Entry {
    id: i64,
    made: bool,
    name: String,
    poster: Option<String>,
    films: i64,
    series: i64,
}

/// Every collection with a film or series in the library that the user may see, by name; for
/// an admin, the ones made here that hold nothing yet too.
pub(super) async fn list(
    State(state): State<DiscoverState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Value>, ApiError> {
    let pool = &state.pool;
    // A bare column beside the one min() takes its value from the row with that minimum
    // (SQLite's rule), so the film's poster is the earliest film's.
    let rows: Vec<ListedRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, c.name, c.poster_path, min(COALESCE(t.release_date, '9999')),
             COALESCE(m.local_poster_key, t.poster_path), count(DISTINCT t.tmdb_id)
         FROM tmdb_collections c
         JOIN tmdb_movies t ON t.collection_id = c.id
         JOIN movies m ON m.match_tmdb_id = t.tmdb_id AND m.missing_since IS NULL
         WHERE {}
         GROUP BY c.id",
        current.access.movie_sql("m")
    )))
    .fetch_all(pool)
    .await?;
    let mut entries: Vec<Entry> = rows
        .into_iter()
        .map(|(id, name, own, _, film, films)| Entry {
            id,
            made: false,
            name,
            poster: own.or(film),
            films,
            series: 0,
        })
        .collect();
    for own in collection::summaries(pool, &current.access, current.user.is_admin).await? {
        match (own.tmdb_collection_id, own.name) {
            (Some(tmdb_id), _) => {
                if let Some(entry) = entries.iter_mut().find(|e| !e.made && e.id == tmdb_id) {
                    entry.series += own.series;
                    continue;
                }
                // Its films are all out of sight: it's listed for the series added to it.
                let (name, poster): (String, Option<String>) =
                    sqlx::query_as("SELECT name, poster_path FROM tmdb_collections WHERE id = ?")
                        .bind(tmdb_id)
                        .fetch_one(pool)
                        .await?;
                entries.push(Entry {
                    id: tmdb_id,
                    made: false,
                    name,
                    poster: poster.or(own.poster_path),
                    films: 0,
                    series: own.series,
                });
            }
            (None, Some(name)) => entries.push(Entry {
                id: own.id,
                made: true,
                name,
                poster: own.poster_path,
                films: own.films,
                series: own.series,
            }),
            (None, None) => {}
        }
    }
    entries.sort_by_cached_key(|e| (e.name.to_lowercase(), e.made, e.id));
    Ok(Json(Value::Array(
        entries
            .into_iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "made": e.made,
                    "name": e.name,
                    "poster": artwork_url("w342", e.poster),
                    "films": e.films,
                    "series": e.series,
                })
            })
            .collect(),
    )))
}

/// TMDB's collection `id`, when a film in it or a series added to it is one the user may see;
/// 404 for any other.
pub(super) async fn collection(
    State(state): State<DiscoverState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let found: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT c.name, c.poster_path, c.backdrop_path FROM tmdb_collections c
             WHERE c.id = ? AND (EXISTS (SELECT 1 FROM tmdb_movies t
                     JOIN movies m ON m.match_tmdb_id = t.tmdb_id AND m.missing_since IS NULL
                     WHERE t.collection_id = c.id AND {movie})
                 OR EXISTS (SELECT 1 FROM collections k
                     JOIN collection_titles ct ON ct.collection_id = k.id
                     JOIN series s ON s.id = ct.series_id AND s.missing_since IS NULL
                     WHERE k.tmdb_collection_id = c.id AND {series}))",
            movie = current.access.movie_sql("m"),
            series = current.access.series_sql("s"),
        )))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let Some((name, poster, backdrop)) = found else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such collection"));
    };
    let looked_up = match (&state.tmdb, crate::settings::discovery(&state.pool).await?) {
        (Some(tmdb), true) => tmdb.collection(id).await.map_err(outside)?.map(|c| c.parts),
        _ => None,
    };
    let all_films = looked_up.is_some();
    let films = match looked_up {
        Some(parts) => parts,
        None => in_library(&state.pool, &current.access, id).await?,
    };
    let series = collection::series(&state.pool, Which::Tmdb(id), &current.access).await?;
    Ok(Json(json!({
        "id": id,
        "made": false,
        "name": name,
        "poster": artwork_url("w342", poster),
        "backdrop": artwork_url("w1280", backdrop),
        "all_films": all_films,
        "items": ordered(&state, &current, films, series).await?,
    })))
}

/// Collection `id`, made in Melete, when it holds a title the user may see (an admin sees it
/// empty too); 404 for any other.
pub(super) async fn made(
    State(state): State<DiscoverState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let pool = &state.pool;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "no such collection");
    let name = collection::name(pool, id).await?.ok_or_else(gone)?;
    let films = collection::films(pool, Which::Made(id), &current.access).await?;
    let series = collection::series(pool, Which::Made(id), &current.access).await?;
    if films.is_empty() && series.is_empty() && !current.user.is_admin {
        return Err(gone());
    }
    let items = ordered(&state, &current, films, series).await?;
    Ok(Json(json!({
        "id": id,
        "made": true,
        "name": name,
        "poster": items.first().map_or(Value::Null, |i| i["poster"].clone()),
        "backdrop": null,
        "all_films": false,
        "items": items,
    })))
}

/// Films and series as DiscoverItems, in release order (a series by its first air date); those
/// without a date yet come last.
async fn ordered(
    state: &DiscoverState,
    current: &CurrentUser,
    films: Vec<Listed>,
    series: Vec<Listed>,
) -> Result<Vec<Value>, ApiError> {
    let known = |d: &Option<String>| d.clone().filter(|d| !d.is_empty());
    let mut dates: HashMap<(bool, i64), Option<String>> = HashMap::new();
    for film in &films {
        dates.insert((false, film.id), known(&film.release_date));
    }
    for one in &series {
        dates.insert((true, one.id), known(&one.first_air_date));
    }
    let mut all = items(state, current, Kind::Movie, films).await?;
    all.extend(items(state, current, Kind::Series, series).await?);
    all.sort_by_cached_key(|item| {
        let key = (
            item["kind"] == "series",
            item["tmdb_id"].as_i64().unwrap_or_default(),
        );
        let date = dates.get(&key).cloned().flatten();
        (date.is_none(), date, key)
    });
    Ok(all)
}

/// A film's TMDB id, title, release date, summary and poster.
type FilmRow = (i64, String, Option<String>, Option<String>, Option<String>);

/// The collection's films in the library that the user may see, as TMDB's details gave them.
async fn in_library(
    pool: &SqlitePool,
    access: &crate::access::Access,
    id: i64,
) -> Result<Vec<Listed>, ApiError> {
    let rows: Vec<FilmRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT t.tmdb_id, t.title, t.release_date, t.overview, t.poster_path
             FROM tmdb_movies t
             JOIN movies m ON m.match_tmdb_id = t.tmdb_id AND m.missing_since IS NULL
             WHERE t.collection_id = ? AND {}",
        access.movie_sql("m")
    )))
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, release_date, overview, poster_path)| Listed {
            id,
            title: Some(title),
            release_date,
            overview,
            poster_path,
            ..Listed::default()
        })
        .collect())
}
