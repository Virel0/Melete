//! Seasons that come out after their series was wanted: listed once TMDB dates one, and
//! monitored when the season before it is, so a show that's followed stays followed.

use sqlx::SqlitePool;

/// Lists each season of a wanted series that isn't listed yet and first airs after the series
/// was wanted (an earlier one was left off for a reason). It's monitored when the season before
/// it is, unless the series is wanted only for single seasons people asked for: those asked for
/// no other. Returns how many it now monitors.
pub async fn follow_new_seasons(pool: &SqlitePool) -> sqlx::Result<usize> {
    let listed: Vec<(i64, i64, bool)> = sqlx::query_as(
        "WITH coming AS (
             SELECT w.id AS series, w.list_id, e.season,
                 (SELECT max(b.season) FROM wanted_seasons b
                  WHERE b.wanted_series_id = w.id AND b.season BETWEEN 1 AND e.season) AS earlier
             FROM wanted_series w JOIN episodes_in_order e ON e.series_tmdb_id = w.tmdb_id
             WHERE e.season > 0
               AND NOT EXISTS (SELECT 1 FROM wanted_seasons s
                               WHERE s.wanted_series_id = w.id AND s.season = e.season)
             GROUP BY w.id, e.season
             HAVING min(e.air_date) >= date(w.added_at, 'unixepoch'))
         INSERT INTO wanted_seasons (wanted_series_id, season, monitored)
         SELECT c.series, c.season,
             EXISTS (SELECT 1 FROM wanted_seasons b
                     WHERE b.wanted_series_id = c.series AND b.season = c.earlier
                       AND b.monitored = 1)
             AND NOT (
                 c.list_id IS NULL
                 AND EXISTS (SELECT 1 FROM requests r
                             WHERE r.wanted_series_id = c.series AND r.state = 'approved')
                 AND NOT EXISTS (SELECT 1 FROM requests r
                                 WHERE r.wanted_series_id = c.series AND r.state = 'approved'
                                   AND r.season IS NULL)
                 -- Every one of several seasons monitored is the whole show, however it came.
                 AND (SELECT count(*) = 1 OR min(b.monitored) = 0 FROM wanted_seasons b
                      WHERE b.wanted_series_id = c.series AND b.season > 0))
         FROM coming c WHERE c.earlier IS NOT NULL
         RETURNING wanted_series_id, season, monitored = 1",
    )
    .fetch_all(pool)
    .await?;
    for (series, season, monitored) in &listed {
        tracing::info!(
            series,
            season,
            monitored,
            "a wanted series has a new season"
        );
    }
    Ok(listed.iter().filter(|(.., monitored)| *monitored).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "A Show" (TMDB 70), wanted on 2026-01-01 with seasons 1 and 2 as `monitored`; season 3
    /// starts later, season 4 has no date yet, and season 9 ended before it was wanted.
    async fn show(monitored: [i64; 2]) -> SqlitePool {
        let pool = crate::db::open_in_memory().await;
        sqlx::query(
            "INSERT INTO users (id, username, password_hash, is_admin, created_at)
                 VALUES (1, 'alice', 'x', 1, 0);
             INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (70, 700, 'A Show', 0);
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type, source,
                     added_at)
                 VALUES (1, 700, 70, 'A Show', 1, 'standard', 'manual', unixepoch('2026-01-01'));
             INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, air_date) VALUES
                 (70, 0, 1, 1, '2026-06-01'), (70, 1, 1, 2, '2024-01-01'),
                 (70, 2, 1, 3, '2025-01-01'), (70, 3, 1, 4, '2026-05-01'), (70, 3, 2, 5, NULL),
                 (70, 4, 1, 6, NULL), (70, 9, 1, 7, '2020-01-01');",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (season, on) in (1..).zip(monitored) {
            sqlx::query(
                "INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, ?, ?)",
            )
            .bind(season)
            .bind(on)
            .execute(&pool)
            .await
            .unwrap();
        }
        pool
    }

    async fn listed(pool: &SqlitePool) -> Vec<(i64, i64)> {
        sqlx::query_as("SELECT season, monitored FROM wanted_seasons ORDER BY season")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    async fn ask(pool: &SqlitePool, season: Option<i64>) {
        sqlx::query(
            "INSERT INTO requests (user_id, kind, tmdb_id, season, title, state, wanted_series_id,
                 created_at, decided_at) VALUES (1, 'series', 70, ?, 'A Show', 'approved', 1, 0, 0)",
        )
        .bind(season)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_new_season_is_followed_like_the_one_before_it() {
        let pool = show([0, 1]).await;
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 1);
        assert_eq!(listed(&pool).await, vec![(1, 0), (2, 1), (3, 1)]);
        // Once: turning it off stands.
        crate::wanted_edit::set_season_monitored(&pool, 1, 3, false)
            .await
            .unwrap();
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 0);
        assert_eq!(listed(&pool).await, vec![(1, 0), (2, 1), (3, 0)]);
        // The next one, dated now, follows that choice: it's listed, and not looked for.
        sqlx::query("UPDATE tmdb_episodes SET air_date = '2027-05-01' WHERE season = 4")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 0);
        assert_eq!(listed(&pool).await.last(), Some(&(4, 0)));
    }

    #[tokio::test]
    async fn who_asked_for_one_season_didnt_ask_for_the_next() {
        let pool = show([0, 1]).await;
        ask(&pool, Some(2)).await;
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 0);
        assert_eq!(listed(&pool).await.last(), Some(&(3, 0)));
        // Someone who asked for all of it did, and so did asking for every season in turn.
        let pool = show([0, 1]).await;
        ask(&pool, Some(2)).await;
        ask(&pool, None).await;
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 1);
        let pool = show([1, 1]).await;
        ask(&pool, Some(1)).await;
        ask(&pool, Some(2)).await;
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_new_arc_of_an_order_by_arcs_is_followed() {
        let pool = show([1, 0]).await;
        // The order's arcs: seasons 1 and 2 of TMDB's are the first, the new one the second.
        sqlx::query(
            "INSERT INTO tmdb_episode_groups (id, series_tmdb_id, name, kind, fetched_at)
                 VALUES ('arcs', 70, 'Story arcs', 5, 0);
             INSERT INTO tmdb_episode_group_episodes (group_id, season, episode, episode_tmdb_id)
                 VALUES ('arcs', 1, 1, 2), ('arcs', 1, 2, 3), ('arcs', 2, 1, 4);
             INSERT INTO series_orders (series_tmdb_id, group_id, chosen_by, chosen_at)
                 VALUES (70, 'arcs', 'admin', 0);
             DELETE FROM wanted_seasons WHERE season = 2;",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(follow_new_seasons(&pool).await.unwrap(), 1);
        assert_eq!(listed(&pool).await, vec![(1, 1), (2, 1)]);
    }
}
