//! What the seasons of the order a series follows are called: an order by story arcs has the
//! arcs' names, and an absolute order, all in one season, is just every episode.

use super::*;

/// TMDB's type for an absolute order.
const ABSOLUTE: i64 = 2;

/// What an absolute order's one season is called.
const EVERY_EPISODE: &str = "All episodes";

/// A season with a name of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct SeasonName {
    pub season: i64,
    pub name: String,
}

/// The names of the seasons of the order the TMDB series follows, in order; a season called
/// what its number says isn't among them, so none for most series.
pub async fn season_names(pool: &SqlitePool, tmdb_id: i64) -> sqlx::Result<Vec<SeasonName>> {
    let one_season: Option<i64> = sqlx::query_scalar(
        "SELECT min(e.season) FROM series_orders o
         JOIN tmdb_episode_groups g ON g.id = o.group_id AND g.kind = ?
         JOIN tmdb_episode_group_episodes e ON e.group_id = g.id AND e.season > 0
         WHERE o.series_tmdb_id = ? HAVING count(DISTINCT e.season) = 1",
    )
    .bind(ABSOLUTE)
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?;
    if let Some(season) = one_season {
        return Ok(vec![SeasonName {
            season,
            name: EVERY_EPISODE.into(),
        }]);
    }
    sqlx::query_as(
        "SELECT s.season, s.name FROM series_orders o
         JOIN tmdb_episode_group_seasons s ON s.group_id = o.group_id
         WHERE o.series_tmdb_id = ? ORDER BY s.season",
    )
    .bind(tmdb_id)
    .fetch_all(pool)
    .await
}

/// SQL that's true of a wanted season `ws` of the wanted series `w` worth listing: every one,
/// but for those left over from another order, which the order chosen since doesn't have and
/// which aren't monitored.
pub const LISTED: &str = "(ws.monitored = 1
    OR NOT EXISTS (SELECT 1 FROM series_orders o WHERE o.series_tmdb_id = w.tmdb_id)
    OR NOT EXISTS (SELECT 1 FROM episodes_in_order e WHERE e.series_tmdb_id = w.tmdb_id)
    OR EXISTS (SELECT 1 FROM episodes_in_order e
               WHERE e.series_tmdb_id = w.tmdb_id AND e.season = ws.season))";
