//! "Featured for you" and titles like one from the local AI, read from the vectors the text
//! encoder made of each title ([`super::vectors`]), with no model loaded. A viewer's picks are
//! the titles nearest what they finished or put in their favourites, set against how crowded
//! the library is around each (`helicon_models::taste`): nothing is trained or kept for anyone,
//! their history is their taste. Titles like one are those whose vectors lie nearest its own.

use sqlx::SqlitePool;

use crate::access::Access;
use crate::ai_picks::{Pick, Title};

/// Who makes "Featured for you" and titles like one (`MELETE_AI_PICKS_BY`): the local AI
/// while it's on, unless an admin chose OpenRouter. Its choices are search's.
pub const PICKS_SETTING: &str = "MELETE_AI_PICKS_BY";

/// Whether picks and titles like one come from the local AI: in a build with it, turned on,
/// and not handed to OpenRouter.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn answers(pool: &SqlitePool) -> sqlx::Result<bool> {
    if !super::BUILT || !super::on(pool).await? {
        return Ok(false);
    }
    let chosen = crate::settings::value(pool, PICKS_SETTING).await?;
    Ok(chosen.as_deref() != Some("openrouter"))
}

/// Whether titles are still waiting for their vectors, so picks may come once they're made.
///
/// # Errors
///
/// When the database can't be read.
pub async fn embedding(pool: &SqlitePool) -> sqlx::Result<bool> {
    let progress = super::vectors::progress(pool).await?;
    Ok(progress.embedded < progress.titles)
}

/// `user`'s picks, best first, from the titles `access` sees that they haven't watched: none
/// when nothing they finished or liked has a vector yet.
///
/// # Errors
///
/// When the database can't be read; always in a build without the local AI.
pub async fn picks(
    pool: &SqlitePool,
    user: i64,
    access: &Access,
) -> anyhow::Result<Option<Vec<Pick>>> {
    #[cfg(feature = "local-ai")]
    return by_taste::picks(pool, user, access).await;
    #[cfg(not(feature = "local-ai"))]
    {
        let _ = (pool, user, access);
        anyhow::bail!("this build has no local AI")
    }
}

/// The titles most like `title`, best first, that `access` sees and `user` hasn't watched:
/// none when `title` has no vector.
///
/// # Errors
///
/// When the database can't be read; always in a build without the local AI.
pub async fn like(
    pool: &SqlitePool,
    title: Title,
    user: i64,
    access: &Access,
) -> anyhow::Result<Option<Vec<Pick>>> {
    #[cfg(feature = "local-ai")]
    return by_taste::like(pool, title, user, access).await;
    #[cfg(not(feature = "local-ai"))]
    {
        let _ = (pool, title, user, access);
        anyhow::bail!("this build has no local AI")
    }
}

#[cfg(feature = "local-ai")]
pub use library::work_out_crowding;

#[cfg(feature = "local-ai")]
mod library;
#[cfg(all(test, feature = "local-ai"))]
mod tests;

#[cfg(feature = "local-ai")]
mod by_taste {
    use std::collections::HashSet;

    use helicon_models::taste::score;
    use sqlx::SqlitePool;

    use super::super::catalogue::TEXT_ENCODER;
    use super::library::{Entry, Library, library};
    use crate::access::Access;
    use crate::ai_picks::{PICKS, Pick, Title};

    /// How many titles a viewer's taste is read from: the latest they finished or liked.
    const HISTORY: i64 = 50;

    /// A title in the library with its vector.
    struct Vectored<'a> {
        title: Title,
        entry: &'a Entry,
    }

    /// A title the viewer finished, or liked and hasn't finished, with its name.
    struct Seen<'a> {
        vector: &'a [f32],
        name: String,
        liked: bool,
    }

    pub async fn picks(
        pool: &SqlitePool,
        user: i64,
        access: &Access,
    ) -> anyhow::Result<Option<Vec<Pick>>> {
        let library = library(pool).await?;
        let (seen, except) = history(pool, user, access, &library).await?;
        if seen.is_empty() {
            return Ok(None);
        }
        let candidates = unwatched(pool, user, access, &except, &library).await?;
        let history: Vec<&[f32]> = seen.iter().map(|s| s.vector).collect();
        let mut scored: Vec<(f32, &Vectored)> = candidates
            .iter()
            .map(|c| {
                let crowded = library.crowding(c.entry);
                (score(&c.entry.vector, crowded, &history), c)
            })
            .filter(|(s, _)| s.is_finite())
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.title.id.cmp(&b.1.title.id)));
        Ok(Some(
            scored
                .into_iter()
                .take(PICKS)
                .map(|(_, c)| Pick {
                    title: c.title,
                    reason: because(&seen, &c.entry.vector),
                })
                .collect(),
        ))
    }

    /// Why a title was picked: the title of the viewer's history it lies nearest.
    fn because(seen: &[Seen], vector: &[f32]) -> String {
        let nearest = seen
            .iter()
            .max_by(|a, b| likeness(a.vector, vector).total_cmp(&likeness(b.vector, vector)));
        match nearest {
            Some(s) if s.liked => format!("Because you like {}", s.name),
            Some(s) => format!("Because you watched {}", s.name),
            None => String::new(),
        }
    }

    fn likeness(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    pub async fn like(
        pool: &SqlitePool,
        title: Title,
        user: i64,
        access: &Access,
    ) -> anyhow::Result<Option<Vec<Pick>>> {
        let sql = if title.series {
            "SELECT x.match_tmdb_id, t.name FROM series x
               JOIN tmdb_series t ON t.tmdb_id = x.match_tmdb_id WHERE x.id = ?"
        } else {
            "SELECT x.match_tmdb_id, t.title FROM movies x
               JOIN tmdb_movies t ON t.tmdb_id = x.match_tmdb_id WHERE x.id = ?"
        };
        let found: Option<(i64, String)> = sqlx::query_as(sql)
            .bind(title.id)
            .fetch_optional(pool)
            .await?;
        let library = library(pool).await?;
        let Some((tmdb_id, name)) = found else {
            return Ok(None);
        };
        let Some(wanted) = library.get(title.series, tmdb_id) else {
            return Ok(None);
        };
        let except = HashSet::from([(title.series, tmdb_id)]);
        let candidates = unwatched(pool, user, access, &except, &library).await?;
        let mut near: Vec<(f32, &Vectored)> = candidates
            .iter()
            .filter(|c| c.entry.vector.len() == wanted.vector.len())
            .map(|c| (likeness(&wanted.vector, &c.entry.vector), c))
            .collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.title.id.cmp(&b.1.title.id)));
        Ok(Some(
            near.into_iter()
                .take(PICKS)
                .map(|(_, c)| Pick {
                    title: c.title,
                    reason: format!("Close to {name}"),
                })
                .collect(),
        ))
    }

    /// The titles with a vector that `user` finished, or put in their favourites, and
    /// `access` sees, latest first; and their kinds and TMDB ids.
    async fn history<'a>(
        pool: &SqlitePool,
        user: i64,
        access: &Access,
        library: &'a Library,
    ) -> sqlx::Result<(Vec<Seen<'a>>, HashSet<(bool, i64)>)> {
        let rows: Vec<(bool, i64, bool, Option<String>)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "WITH seen (series, id, at, liked) AS (
                     SELECT f.series_id IS NOT NULL, coalesce(f.movie_id, f.series_id),
                            max(p.updated_at), 0
                       FROM playback_progress p JOIN media_files f ON f.id = p.file_id
                      WHERE p.user_id = ?1 AND p.watched = 1
                        AND (f.movie_id IS NOT NULL OR f.series_id IS NOT NULL)
                      GROUP BY f.movie_id, f.series_id
                     UNION ALL
                     SELECT series_id IS NOT NULL, coalesce(movie_id, series_id), added_at, 1
                       FROM favourites WHERE user_id = ?1
                 )
                 SELECT s.series, coalesce(m.match_tmdb_id, x.match_tmdb_id), min(s.liked),
                        coalesce(tm.title, ts.name)
                   FROM seen s
                   LEFT JOIN movies m ON s.series = 0 AND m.id = s.id AND {movie}
                   LEFT JOIN series x ON s.series = 1 AND x.id = s.id AND {series}
                   LEFT JOIN tmdb_movies tm ON tm.tmdb_id = m.match_tmdb_id
                   LEFT JOIN tmdb_series ts ON ts.tmdb_id = x.match_tmdb_id
                   LEFT JOIN tmdb_movie_vectors mv
                          ON mv.tmdb_id = m.match_tmdb_id AND mv.model = ?2
                   LEFT JOIN tmdb_series_vectors sv
                          ON sv.tmdb_id = x.match_tmdb_id AND sv.model = ?2
                  WHERE mv.tmdb_id IS NOT NULL OR sv.tmdb_id IS NOT NULL
                  GROUP BY s.series, s.id
                  ORDER BY max(s.at) DESC, s.series, s.id LIMIT ?3",
                movie = access.movie_sql("m"),
                series = access.series_sql("x"),
            )))
            .bind(user)
            .bind(TEXT_ENCODER.id)
            .bind(HISTORY)
            .fetch_all(pool)
            .await?;
        let mut kinds = HashSet::new();
        let mut seen = Vec::new();
        for (series, tmdb_id, liked, name) in rows {
            if let Some(entry) = library.get(series, tmdb_id) {
                kinds.insert((series, tmdb_id));
                seen.push(Seen {
                    vector: &entry.vector,
                    name: name.unwrap_or_default(),
                    liked,
                });
            }
        }
        Ok((seen, kinds))
    }

    /// The present titles with a vector that `access` sees and `user` hasn't watched, each
    /// TMDB entry once, except those in `except` (by kind and TMDB id).
    async fn unwatched<'a>(
        pool: &SqlitePool,
        user: i64,
        access: &Access,
        except: &HashSet<(bool, i64)>,
        library: &'a Library,
    ) -> sqlx::Result<Vec<Vectored<'a>>> {
        let watched: Vec<(bool, i64)> = sqlx::query_as(
            "SELECT DISTINCT f.series_id IS NOT NULL, coalesce(f.movie_id, f.series_id)
               FROM playback_progress p JOIN media_files f ON f.id = p.file_id
              WHERE p.user_id = ?1 AND p.watched = 1
                AND (f.movie_id IS NOT NULL OR f.series_id IS NOT NULL)",
        )
        .bind(user)
        .fetch_all(pool)
        .await?;
        let watched: HashSet<(bool, i64)> = watched.into_iter().collect();
        let rows: Vec<(bool, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT 0, x.id, x.match_tmdb_id FROM movies x
              WHERE x.match_tmdb_id IS NOT NULL AND x.missing_since IS NULL AND {movie}
             UNION ALL
             SELECT 1, x.id, x.match_tmdb_id FROM series x
              WHERE x.match_tmdb_id IS NOT NULL AND x.missing_since IS NULL AND {series}
             ORDER BY 1, 2",
            movie = access.movie_sql("x"),
            series = access.series_sql("x"),
        )))
        .fetch_all(pool)
        .await?;
        let mut taken = except.clone();
        Ok(rows
            .into_iter()
            .filter(|(series, id, _)| !watched.contains(&(*series, *id)))
            .filter_map(|(series, id, tmdb_id)| {
                let entry = library.get(series, tmdb_id)?;
                taken.insert((series, tmdb_id)).then_some(Vectored {
                    title: Title { series, id },
                    entry,
                })
            })
            .collect())
    }
}
