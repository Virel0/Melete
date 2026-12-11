//! The world's interest: popular on TMDB, a film series someone follows, a series still airing.

use super::*;

#[test]
fn the_worlds_interest_keeps_a_title_longer() {
    assert_eq!(of(&film(8)).unwrap().2, 50);
    let popular = Facts {
        popularity: Some(120.0),
        ..film(8)
    };
    assert_eq!(of(&popular).unwrap().2, 40);
    let widely_voted = Facts {
        tmdb_votes: Some(25_000),
        ..film(8)
    };
    assert_eq!(of(&widely_voted).unwrap().2, 40);
    // An ordinary catalogue title isn't popular.
    let ordinary = Facts {
        popularity: Some(12.0),
        tmdb_votes: Some(800),
        ..film(8)
    };
    assert_eq!(of(&ordinary).unwrap().2, 50);
    let followed = Facts {
        followed: true,
        ..film(8)
    };
    assert_eq!(of(&followed).unwrap().2, 35);
    let airing = Facts {
        series: true,
        airing: true,
        ..film(8)
    };
    assert_eq!(of(&airing).unwrap().2, 35);
    // All of them: too little left to suggest.
    let all = Facts {
        popularity: Some(120.0),
        followed: true,
        airing: true,
        ..film(8)
    };
    assert_eq!(of(&all), None);
}

#[tokio::test]
async fn the_worlds_interest_is_read_from_what_tmdb_gave() {
    let pool = crate::db::open_in_memory().await;
    let old = unix_now() - 730 * DAY;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m'),
             (2, 'shows', 'shows', '/s');
         INSERT INTO tmdb_collections (id, name) VALUES (7, 'A film series');
         INSERT INTO tmdb_movies (tmdb_id, title, year, genres, fetched_at, collection_id,
             popularity) VALUES (11, 'First', 2001, '[]', 0, 7, 3.5),
             (12, 'Second', 2003, '[]', 0, 7, 140.0), (13, 'Alone', 2004, '[]', 0, NULL, NULL);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (1, 1, 'First', 'First', 1, 'matched', 11),
             (2, 1, 'Second', 'Second', 1, 'matched', 12),
             (3, 1, 'Alone', 'Alone', 1, 'matched', 13);
         INSERT INTO tmdb_series (tmdb_id, name, year, genres, fetched_at, status) VALUES
             (21, 'Running', 2010, '[]', 0, 'Returning Series'),
             (22, 'Over', 2010, '[]', 0, 'Ended');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
             match_status, match_tmdb_id) VALUES (1, 2, 'Running', 'Running', 1, 'matched', 21),
             (2, 2, 'Over', 'Over', 1, 'matched', 22);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, added_at,
             movie_id, series_id, season, episode, first_seen_generation, seen_generation)
             VALUES (1, 1, 'First/f.mkv', 8000000000, 1, {old}, 1, NULL, NULL, NULL, 1, 1),
                 (2, 1, 'Second/s.mkv', 8000000000, 1, {old}, 2, NULL, NULL, NULL, 1, 1),
                 (3, 1, 'Alone/a.mkv', 8000000000, 1, {old}, 3, NULL, NULL, NULL, 1, 1),
                 (4, 2, 'Running/S01E01.mkv', 2000000000, 1, {old}, NULL, 1, 1, 1, 1, 1),
                 (5, 2, 'Over/S01E01.mkv', 2000000000, 1, {old}, NULL, 2, 1, 1, 1, 1);"
    )))
    .execute(&pool)
    .await
    .unwrap();
    // Someone still using Melete finished the first film of the series.
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, play_count,
             updated_at) VALUES (?, 1, 0, 1, 1, ?)",
    )
    .bind(alice)
    .bind(unix_now())
    .execute(&pool)
    .await
    .unwrap();
    let found: Vec<(bool, i64, Option<f64>, bool, bool)> = facts(&pool, unix_now())
        .await
        .unwrap()
        .iter()
        .map(|f| (f.series, f.id, f.popularity, f.followed, f.airing))
        .collect();
    assert_eq!(
        found,
        [
            (false, 1, Some(3.5), false, false),
            (false, 2, Some(140.0), true, false),
            (false, 3, None, false, false),
            (true, 1, None, false, true),
            (true, 2, None, false, false),
        ]
    );
}
