use super::*;
use crate::db;

/// Each download's id and the download that superseded it, as the list gives them.
async fn superseded(pool: &SqlitePool) -> Vec<(i64, Option<i64>)> {
    let mut all: Vec<(i64, Option<i64>)> = list(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|d| (d.id, d.superseded_by))
        .collect();
    all.sort_unstable();
    all
}

/// A Soulseek download `id` of wanted song `song`: `state`, grabbed at `added`, finished at
/// `completed`.
async fn song(
    pool: &SqlitePool,
    id: i64,
    song: i64,
    state: &str,
    added: i64,
    completed: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO downloads (id, source, soulseek, title, wanted_song_id, decision, state,
             message, added_at, updated_at, completed_at)
         VALUES (?1, 'soulseek', json_object('username', 'user' || ?1, 'folder', 'f', 'parts', json_array()),
                 'Artist - Song', ?2, '{}', ?3,
                 CASE ?3 WHEN 'failed' THEN 'slskd couldn''t queue it: User appears to be offline' END,
                 ?4, coalesce(?5, ?4), ?5)",
    )
    .bind(id)
    .bind(song)
    .bind(state)
    .bind(added)
    .bind(completed)
    .execute(pool)
    .await
    .unwrap();
}

async fn songs(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO wanted_songs (id, title, artist, source, added_at) VALUES
             (1, 'Song', 'Artist', 'manual', 0), (2, 'Other', 'Artist', 'manual', 0);",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_failed_try_is_superseded_once_a_later_one_brings_the_song_in() {
    let pool = db::open_in_memory().await;
    songs(&pool).await;
    song(&pool, 1, 1, "failed", 100, None).await;
    // Another song's failure, and one whose song is still on its way, stay failures.
    song(&pool, 2, 2, "failed", 100, None).await;
    assert_eq!(superseded(&pool).await, [(1, None), (2, None)]);
    song(&pool, 3, 1, "imported", 90_000, Some(90_300)).await;
    song(&pool, 4, 2, "downloading", 90_000, None).await;
    assert_eq!(
        superseded(&pool).await,
        [(1, Some(3)), (2, None), (3, None), (4, None)]
    );
    let one = get(&pool, 1).await.unwrap().unwrap();
    assert_eq!((one.state.as_str(), one.superseded_by), ("failed", Some(3)));
    let json = serde_json::to_value(get(&pool, 2).await.unwrap().unwrap()).unwrap();
    assert_eq!(json["superseded_by"], serde_json::Value::Null);
}

#[tokio::test]
async fn a_try_grabbed_beside_the_one_that_worked_is_superseded_whichever_came_first() {
    let pool = db::open_in_memory().await;
    songs(&pool).await;
    // Grabbed the same moment: the one that worked first, then the one that failed.
    song(&pool, 1, 1, "imported", 100, Some(160)).await;
    song(&pool, 2, 1, "failed", 100, None).await;
    // And the other way round.
    song(&pool, 3, 2, "failed", 100, None).await;
    song(&pool, 4, 2, "imported", 100, Some(130)).await;
    assert_eq!(
        superseded(&pool).await,
        [(1, None), (2, Some(1)), (3, Some(4)), (4, None)]
    );
}

#[tokio::test]
async fn a_failed_upgrade_stays_a_failure_until_something_newer_comes_in() {
    let pool = db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES
             (1, 1, 'Film', 1, 'manual', 0), (2, 2, 'Another', 1, 'manual', 0);
         INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
             VALUES (1, 'a', 'Artist', 1, 'all', 'manual', 0);
         INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at)
             VALUES (1, 1, 'rg', 'Album', 1, 'manual', 0);
         INSERT INTO downloads (id, infohash, title, wanted_movie_id, wanted_album_id, decision, state,
                 added_at, updated_at, completed_at) VALUES
             -- The film came in, then an upgrade of it failed.
             (1, lower(hex(randomblob(20))), 'Film.1080p', 1, NULL, '{}', 'imported', 10, 20, 20),
             (2, lower(hex(randomblob(20))), 'Film.2160p', 1, NULL, '{}', 'failed', 100, 100, NULL),
             -- Another film coming in says nothing of this one.
             (3, lower(hex(randomblob(20))), 'Another.1080p', 2, NULL, '{}', 'imported', 100, 200, 200),
             (4, lower(hex(randomblob(20))), 'Artist - Album', NULL, 1, '{}', 'failed', 100, 100, NULL),
             (5, lower(hex(randomblob(20))), 'Artist - Album [FLAC]', NULL, 1, '{}', 'imported', 150, 200, 200);",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        superseded(&pool).await,
        [(1, None), (2, None), (3, None), (4, Some(5)), (5, None)]
    );
    sqlx::raw_sql(
        "INSERT INTO downloads (id, infohash, title, wanted_movie_id, decision, state, added_at,
             updated_at, completed_at)
         VALUES (6, lower(hex(randomblob(20))), 'Film.2160p.Other', 1, '{}', 'imported', 300, 400, 400);",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(superseded(&pool).await[1], (2, Some(6)));
}

#[tokio::test]
async fn an_episode_is_superseded_by_a_download_that_brought_every_episode_it_was_for() {
    let pool = db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO wanted_series (id, tvdb_id, title, monitored, series_type, source, added_at) VALUES
             (1, 1, 'A Show', 1, 'standard', 'manual', 0), (2, 2, 'Another', 1, 'standard', 'manual', 0);
         INSERT INTO downloads (id, infohash, title, wanted_series_id, season, episode, episodes,
                 seasons, decision, state, added_at, updated_at, completed_at) VALUES
             (1, lower(hex(randomblob(20))), 'S01E03', 1, 1, 3, NULL, NULL, '{}', 'failed', 100, 100, NULL),
             (2, lower(hex(randomblob(20))), 'S01', 1, 1, NULL, NULL, NULL, '{}', 'failed', 100, 100, NULL),
             (3, lower(hex(randomblob(20))), 'S01 part', 1, 1, NULL, '[3,4]', NULL, '{}', 'failed', 100, 100, NULL),
             (4, lower(hex(randomblob(20))), 'S02E02', 1, 2, 2, NULL, NULL, '{}', 'failed', 100, 100, NULL),
             (5, lower(hex(randomblob(20))), 'S01E05', 1, 1, 5, NULL, NULL, '{}', 'failed', 100, 100, NULL),
             -- Episodes 2 and 3 of season 1.
             (6, lower(hex(randomblob(20))), 'S01 pack', 1, 1, NULL, '[2,3]', NULL, '{}', 'imported', 150, 200, 200),
             -- Season 3, and episodes 1 and 2 of season 2 with it.
             (7, lower(hex(randomblob(20))), 'S02-S03', 1, 3, NULL, NULL, '{\"2\":[1,2]}', '{}', 'imported', 150, 200, 200),
             -- Another series' whole first season.
             (8, lower(hex(randomblob(20))), 'Another S01', 2, 1, NULL, NULL, NULL, '{}', 'imported', 150, 200, 200),
             -- Part of season 4 that was one episode, brought in on its own.
             (10, lower(hex(randomblob(20))), 'S04 part', 1, 4, NULL, '[6]', NULL, '{}', 'failed', 100, 100, NULL),
             (11, lower(hex(randomblob(20))), 'S04E06', 1, 4, 6, NULL, NULL, '{}', 'imported', 150, 200, 200);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let firsts = |all: Vec<(i64, Option<i64>)>| all.into_iter().take(5).collect::<Vec<_>>();
    assert_eq!(
        firsts(superseded(&pool).await),
        [(1, Some(6)), (2, None), (3, None), (4, Some(7)), (5, None)]
    );
    assert!(superseded(&pool).await.contains(&(10, Some(11))));
    // The whole of season 1 brings in everything that was for it.
    sqlx::raw_sql(
        "INSERT INTO downloads (id, infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, completed_at)
         VALUES (9, lower(hex(randomblob(20))), 'S01 complete', 1, 1, '{}', 'imported', 300, 400, 400);",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        firsts(superseded(&pool).await),
        [
            (1, Some(6)),
            (2, Some(9)),
            (3, Some(9)),
            (4, Some(7)),
            (5, Some(9))
        ]
    );
}

#[tokio::test]
async fn health_and_activity_leave_out_a_superseded_failure() {
    let pool = db::open_in_memory().await;
    songs(&pool).await;
    let now = crate::db::unix_now();
    song(&pool, 1, 1, "failed", now - 60, None).await;
    let failed = |health: &crate::admin_health::Health| {
        health
            .areas
            .iter()
            .flat_map(|a| &a.findings)
            .filter(|f| f.code == "downloads_failed")
            .map(|f| f.count)
            .sum::<i64>()
    };
    let shown = |all: Vec<crate::progress::Progress>| {
        let mut ids: Vec<i64> = all.iter().filter_map(|p| p.download_id).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(failed(&crate::admin_health::check(&pool).await.unwrap()), 1);
    assert_eq!(shown(crate::progress::list(&pool).await.unwrap()), [1]);
    song(&pool, 2, 1, "imported", now - 30, Some(now)).await;
    assert_eq!(failed(&crate::admin_health::check(&pool).await.unwrap()), 0);
    assert_eq!(shown(crate::progress::list(&pool).await.unwrap()), [2]);
}
