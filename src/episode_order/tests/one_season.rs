//! A long series whose files are mostly numbered from the first episode, switched from TMDB's
//! own seasons to a group that has them all in one season.

use super::*;
use crate::library::{Library, LibraryKind, scan};

/// "Long Anime" (TMDB 100) as TMDB lists it: seasons of 10, 12 and 8 episodes (TMDB ids 1001 to
/// 1030); and a group "All" that has every episode in one season. Its folder, scanned and
/// matched, holds the first three named S01E01 to S01E03, the 4th to the 16th named from the
/// first episode ("Long Anime - 04"), and the rest named both ways, by TMDB's seasons ("Long
/// Anime - S02E07 - 017 - Title"). Returns the pool and the folder, which must outlive it.
async fn long_anime() -> (SqlitePool, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut names: Vec<String> = (1..=3)
        .map(|e| format!("Long Anime/Long Anime - S01E{e:02}.mkv"))
        .collect();
    names.extend((4..=16).map(|n| format!("Long Anime/[Group] Long Anime - {n:02} [1080p].mkv")));
    names.extend((17..=30).map(|n| {
        let (season, episode) = if n <= 22 { (2, n - 10) } else { (3, n - 22) };
        format!("Long Anime/Long Anime - S{season:02}E{episode:02} - {n:03} - Title.mkv")
    }));
    for name in &names {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }
    let pool = crate::db::open_in_memory().await;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', ?)")
        .bind(dir.path().to_string_lossy().into_owned())
        .execute(&pool)
        .await
        .unwrap();
    scan(&pool, &library(&dir)).await.unwrap();
    sqlx::query(
        "INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (100, 200, 'Long Anime', 10);
         INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30)
             SELECT 100, CASE WHEN i <= 10 THEN 1 WHEN i <= 22 THEN 2 ELSE 3 END,
                    CASE WHEN i <= 10 THEN i WHEN i <= 22 THEN i - 10 ELSE i - 22 END, 1000 + i
             FROM n;
         UPDATE series SET match_tmdb_id = 100;
         INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type, source,
                 added_at, series_id)
             VALUES (1, 200, 100, 'Long Anime', 1, 'anime', 'manual', 0, 1);
         INSERT INTO wanted_seasons (wanted_series_id, season, monitored)
             VALUES (1, 1, 1), (1, 2, 1), (1, 3, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    add_group(&pool, "all", "All", &[30]).await;
    crate::library::absolute::number(&pool).await.unwrap();
    (pool, dir)
}

fn library(dir: &tempfile::TempDir) -> Library {
    Library {
        id: 1,
        name: "anime".into(),
        kind: LibraryKind::Shows,
        path: dir.path().to_path_buf(),
    }
}

/// The files' episodes by season, as a count per season.
async fn file_seasons(pool: &SqlitePool) -> Vec<(i64, i64)> {
    sqlx::query_as(
        "SELECT season, count(*) FROM media_files WHERE season IS NOT NULL
         GROUP BY season ORDER BY season",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// The season and episode of the file whose name holds `name`.
async fn numbered_as(pool: &SqlitePool, name: &str) -> (Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT season, episode FROM media_files WHERE rel_path LIKE '%' || ? || '%'")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn files_numbered_from_the_first_follow_a_one_season_group_and_stay_there() {
    let (pool, dir) = long_anime().await;
    // TMDB's own seasons first: names with a season and episode keep them.
    assert_eq!(file_seasons(&pool).await, vec![(1, 10), (2, 12), (3, 8)]);
    assert_eq!(numbered_as(&pool, "S02E07 - 017").await, (Some(2), Some(7)));
    choose(&pool, 100, Some("all"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 30)]);
    assert_eq!(
        numbered_as(&pool, "S02E07 - 017").await,
        (Some(1), Some(17))
    );
    assert_eq!(
        numbered_as(&pool, "Long Anime - 12 ").await,
        (Some(1), Some(12))
    );
    // A scan after the switch reads the names again and keeps what the switch worked out.
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 30)]);
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    // Back to TMDB's own order: the names' seasons again.
    choose(&pool, 100, None, ChosenBy::Admin, 60).await.unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 10), (2, 12), (3, 8)]);
    assert_eq!(numbered_as(&pool, "S02E07 - 017").await, (Some(2), Some(7)));
}

#[tokio::test]
async fn a_group_holds_the_files_numbered_from_the_first_as_it_would_number_them() {
    let (pool, _dir) = long_anime().await;
    add_group(&pool, "half", "Half", &[15]).await;
    let holds: Vec<(String, usize)> = offered(&pool, 100)
        .await
        .unwrap()
        .into_iter()
        .map(|g| (g.group_id, g.covered))
        .collect();
    // "All" numbers all 30 files; "Half" has the first 15 episodes only, and would leave the
    // 16th without a number and the rest named for seasons it doesn't have.
    assert_eq!(holds, vec![("all".into(), 30), ("half".into(), 15)]);
}
