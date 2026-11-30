//! Collections an admin puts together, beside TMDB's collections of films. One made in Melete
//! has a name and holds films and series ("Wizarding World"). A series added to TMDB's
//! collection joins its films there ("Demon Slayer" and its films): TMDB's collection keeps its
//! name and films, and a row tied to it holds the series added. Taking a title out, or deleting
//! a collection, never removes a title from the library.
//!
//! A title is added by its id in the library, and only once it's matched: a collection's page
//! shows titles by their TMDB details, as TMDB's collections do.

use sqlx::SqlitePool;

use crate::access::Access;
use crate::db::now_ms;
use crate::tmdb::Listed;

/// Why a collection couldn't be changed.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such collection.
    NotFound,
    /// No such film or series in the library.
    NoTitle,
    Invalid(&'static str),
}

/// The longest name a collection can have, in characters.
pub const NAME_MAX: usize = 80;

/// A name as typed: trimmed, 1 to [`NAME_MAX`] characters, no control characters.
pub fn clean_name(name: &str) -> Result<String, Refused> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(Refused::Invalid(
            "a collection's name is 1 to 80 characters, with no control characters",
        ));
    }
    Ok(name.to_owned())
}

/// A collection, as its address names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// Made in Melete, by its id here.
    Made(i64),
    /// TMDB's, by TMDB's id.
    Tmdb(i64),
}

/// A film or a series in the library, by its id there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Title {
    Movie(i64),
    Series(i64),
}

impl Title {
    fn table(self) -> &'static str {
        match self {
            Self::Movie(_) => "movies",
            Self::Series(_) => "series",
        }
    }

    fn column(self) -> &'static str {
        match self {
            Self::Movie(_) => "movie_id",
            Self::Series(_) => "series_id",
        }
    }

    fn id(self) -> i64 {
        match self {
            Self::Movie(id) | Self::Series(id) => id,
        }
    }
}

/// Makes a collection named `name`.
pub async fn create(pool: &SqlitePool, name: &str) -> anyhow::Result<Result<i64, Refused>> {
    let name = match clean_name(name) {
        Ok(name) => name,
        Err(refused) => return Ok(Err(refused)),
    };
    let now = now_ms();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO collections (name, created_at, updated_at) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(&name)
    .bind(now)
    .bind(now)
    .fetch_one(pool)
    .await?;
    tracing::info!(collection = id, "collection made");
    Ok(Ok(id))
}

/// Renames collection `id`, made in Melete.
pub async fn rename(pool: &SqlitePool, id: i64, name: &str) -> anyhow::Result<Result<(), Refused>> {
    let name = match clean_name(name) {
        Ok(name) => name,
        Err(refused) => return Ok(Err(refused)),
    };
    let changed = sqlx::query(
        "UPDATE collections SET name = ?, updated_at = ? WHERE id = ? AND name IS NOT NULL",
    )
    .bind(&name)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(if changed == 0 {
        Err(Refused::NotFound)
    } else {
        Ok(())
    })
}

/// Deletes collection `id`, made in Melete. Its titles stay in the library.
pub async fn delete(pool: &SqlitePool, id: i64) -> anyhow::Result<Result<(), Refused>> {
    let gone = sqlx::query("DELETE FROM collections WHERE id = ? AND name IS NOT NULL")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected();
    if gone == 0 {
        return Ok(Err(Refused::NotFound));
    }
    tracing::info!(collection = id, "collection deleted");
    Ok(Ok(()))
}

/// The row holding `which`'s titles: a made one's own; for TMDB's, the row tied to it, made
/// now when `make` (TMDB's collection must be known). None when there's no such collection, or
/// no row yet.
async fn row(pool: &SqlitePool, which: Which, make: bool) -> sqlx::Result<Option<i64>> {
    match which {
        Which::Made(id) => {
            sqlx::query_scalar("SELECT id FROM collections WHERE id = ? AND name IS NOT NULL")
                .bind(id)
                .fetch_optional(pool)
                .await
        }
        Which::Tmdb(tmdb_id) => {
            if make {
                let now = now_ms();
                sqlx::query(
                    "INSERT INTO collections (tmdb_collection_id, created_at, updated_at)
                     SELECT id, ?2, ?2 FROM tmdb_collections WHERE id = ?1
                     ON CONFLICT (tmdb_collection_id) DO NOTHING",
                )
                .bind(tmdb_id)
                .bind(now)
                .execute(pool)
                .await?;
            }
            sqlx::query_scalar("SELECT id FROM collections WHERE tmdb_collection_id = ?")
                .bind(tmdb_id)
                .fetch_optional(pool)
                .await
        }
    }
}

/// Adds `title` to `which`. TMDB's collections take series only: their films are TMDB's.
pub async fn add(
    pool: &SqlitePool,
    which: Which,
    title: Title,
) -> anyhow::Result<Result<(), Refused>> {
    if let (Which::Tmdb(_), Title::Movie(_)) = (which, title) {
        return Ok(Err(Refused::Invalid(
            "TMDB says which films are in its collections; make a collection to put films together",
        )));
    }
    let matched: Option<Option<i64>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT match_tmdb_id FROM {} WHERE id = ? AND missing_since IS NULL",
        title.table()
    )))
    .bind(title.id())
    .fetch_optional(pool)
    .await?;
    match matched {
        None => return Ok(Err(Refused::NoTitle)),
        Some(None) => {
            return Ok(Err(Refused::Invalid(
                "match it first: a collection shows its titles by their TMDB details",
            )));
        }
        Some(Some(_)) => {}
    }
    let Some(id) = row(pool, which, true).await? else {
        return Ok(Err(Refused::NotFound));
    };
    let now = now_ms();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO collection_titles (collection_id, {}, added_at) VALUES (?, ?, ?)
         ON CONFLICT DO NOTHING",
        title.column()
    )))
    .bind(id)
    .bind(title.id())
    .bind(now)
    .execute(pool)
    .await?;
    sqlx::query("UPDATE collections SET updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;
    tracing::info!(collection = id, ?title, "added to a collection");
    Ok(Ok(()))
}

/// Takes `title` out of `which`; a row tied to TMDB's collection goes once it holds nothing.
pub async fn remove(
    pool: &SqlitePool,
    which: Which,
    title: Title,
) -> anyhow::Result<Result<(), Refused>> {
    let Some(id) = row(pool, which, false).await? else {
        return Ok(Err(if let Which::Tmdb(_) = which {
            Refused::NoTitle
        } else {
            Refused::NotFound
        }));
    };
    let gone = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM collection_titles WHERE collection_id = ? AND {} = ?",
        title.column()
    )))
    .bind(id)
    .bind(title.id())
    .execute(pool)
    .await?
    .rows_affected();
    if gone == 0 {
        return Ok(Err(Refused::NoTitle));
    }
    sqlx::query(
        "DELETE FROM collections WHERE id = ?1 AND tmdb_collection_id IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM collection_titles WHERE collection_id = ?1)",
    )
    .bind(id)
    .execute(pool)
    .await?;
    tracing::info!(collection = id, ?title, "taken out of a collection");
    Ok(Ok(()))
}

/// The collections `title` was added to, each as its address names it with its name.
pub async fn of_title(pool: &SqlitePool, title: Title) -> sqlx::Result<Vec<(Which, String)>> {
    let rows: Vec<(i64, Option<i64>, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, c.tmdb_collection_id, COALESCE(c.name, t.name)
         FROM collection_titles ct
         JOIN collections c ON c.id = ct.collection_id
         LEFT JOIN tmdb_collections t ON t.id = c.tmdb_collection_id
         WHERE ct.{} = ?
         ORDER BY COALESCE(c.name, t.name) COLLATE NOCASE, c.id",
        title.column()
    )))
    .bind(title.id())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, tmdb, name)| (tmdb.map_or(Which::Made(id), Which::Tmdb), name))
        .collect())
}

/// A collection as its list shows it, for a user: how many of its films and series they may
/// see, and the earliest one's poster.
#[derive(Debug, sqlx::FromRow)]
pub struct Summary {
    pub id: i64,
    pub tmdb_collection_id: Option<i64>,
    /// Its own name; None for one tied to TMDB's, which takes TMDB's.
    pub name: Option<String>,
    pub films: i64,
    pub series: i64,
    pub poster_path: Option<String>,
}

/// What a collection holds that `access` sees, as `(kind, poster, date)` rows: `{}` is the
/// collection's id column.
fn members_sql(access: &Access, id: &str) -> String {
    format!(
        "SELECT 'movie' AS kind, COALESCE(m.local_poster_key, t.poster_path) AS poster,
             t.release_date AS date
         FROM collection_titles ct
         JOIN movies m ON m.id = ct.movie_id AND m.missing_since IS NULL
         JOIN tmdb_movies t ON t.tmdb_id = m.match_tmdb_id
         WHERE ct.collection_id = {id} AND {movie}
         UNION ALL
         SELECT 'series', COALESCE(s.local_poster_key, t.poster_path), t.first_air_date
         FROM collection_titles ct
         JOIN series s ON s.id = ct.series_id AND s.missing_since IS NULL
         JOIN tmdb_series t ON t.tmdb_id = s.match_tmdb_id
         WHERE ct.collection_id = {id} AND {series}",
        movie = access.movie_sql("m"),
        series = access.series_sql("s"),
    )
}

/// Every collection row with what of it `access` sees; `empty` keeps the made ones that show
/// nothing (for an admin, who fills them).
pub async fn summaries(
    pool: &SqlitePool,
    access: &Access,
    empty: bool,
) -> sqlx::Result<Vec<Summary>> {
    let members = members_sql(access, "c.id");
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT * FROM (
             SELECT c.id, c.tmdb_collection_id, c.name,
                 (SELECT count(*) FROM ({members}) WHERE kind = 'movie') AS films,
                 (SELECT count(*) FROM ({members}) WHERE kind = 'series') AS series,
                 (SELECT poster FROM ({members}) ORDER BY date IS NULL, date LIMIT 1)
                     AS poster_path
             FROM collections c
         )
         WHERE films + series > 0 OR (?1 AND name IS NOT NULL)"
    )))
    .bind(empty)
    .fetch_all(pool)
    .await
}

/// A title's TMDB id, name, first date, summary and poster.
type TitleRow = (i64, String, Option<String>, Option<String>, Option<String>);

/// The films `which`'s row holds that `access` sees, as TMDB's details give them.
pub async fn films(pool: &SqlitePool, which: Which, access: &Access) -> sqlx::Result<Vec<Listed>> {
    let Some(id) = row(pool, which, false).await? else {
        return Ok(Vec::new());
    };
    let rows: Vec<TitleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT t.tmdb_id, t.title, t.release_date, t.overview, t.poster_path
             FROM collection_titles ct
             JOIN movies m ON m.id = ct.movie_id AND m.missing_since IS NULL
             JOIN tmdb_movies t ON t.tmdb_id = m.match_tmdb_id
             WHERE ct.collection_id = ? AND {}",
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

/// The series `which`'s row holds that `access` sees, as TMDB's details give them.
pub async fn series(pool: &SqlitePool, which: Which, access: &Access) -> sqlx::Result<Vec<Listed>> {
    let Some(id) = row(pool, which, false).await? else {
        return Ok(Vec::new());
    };
    let rows: Vec<TitleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT t.tmdb_id, t.name, t.first_air_date, t.overview, t.poster_path
             FROM collection_titles ct
             JOIN series s ON s.id = ct.series_id AND s.missing_since IS NULL
             JOIN tmdb_series t ON t.tmdb_id = s.match_tmdb_id
             WHERE ct.collection_id = ? AND {}",
        access.series_sql("s")
    )))
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, first_air_date, overview, poster_path)| Listed {
            id,
            name: Some(name),
            first_air_date,
            overview,
            poster_path,
            ..Listed::default()
        })
        .collect())
}

/// A made collection's name, when there's one with id `id`.
pub async fn name(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT name FROM collections WHERE id = ? AND name IS NOT NULL")
        .bind(id)
        .fetch_optional(pool)
        .await
}

#[cfg(test)]
mod tests;
