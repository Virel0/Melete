//! A long series whose files are mostly numbered from the first episode, switched from TMDB's
//! own seasons to a group that has them all in one season.

use super::*;
use crate::library::{Library, LibraryKind, scan};

/// "Long Anime" with TMDB's seasons of 10, 12 and 8 episodes ([`scanned`]). Its folder holds the
/// first three named S01E01 to S01E03, the 4th to the 16th named from the first episode ("Long
/// Anime - 04"), and the rest named both ways, by TMDB's seasons ("Long Anime - S02E07 - 017 -
/// Title").
async fn long_anime() -> (SqlitePool, tempfile::TempDir) {
    let mut names: Vec<String> = (1..=3)
        .map(|e| format!("Long Anime/Long Anime - S01E{e:02}.mkv"))
        .collect();
    names.extend((4..=16).map(|n| format!("Long Anime/[Group] Long Anime - {n:02} [1080p].mkv")));
    names.extend((17..=30).map(|n| {
        let (season, episode) = if n <= 22 { (2, n - 10) } else { (3, n - 22) };
        format!("Long Anime/Long Anime - S{season:02}E{episode:02} - {n:03} - Title.mkv")
    }));
    scanned(&names, &[10, 12, 8]).await
}

/// A library holding `names` (each under the show's folder), scanned, and matched to TMDB 100,
/// whose own seasons have `seasons` episodes (TMDB ids from 1001 on), and which has a group
/// "All" of every episode in one season; wanted, every season monitored; numbered from the first
/// where it can be. Returns the pool and the folder, which must outlive it.
async fn scanned(names: &[String], seasons: &[i64]) -> (SqlitePool, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    for name in names {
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
         UPDATE series SET match_tmdb_id = 100;
         INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type, source,
                 added_at, series_id)
             VALUES (1, 200, 100, 'Long Anime', 1, 'anime', 'manual', 0, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut id = 1001;
    for (season, count) in (1..).zip(seasons) {
        sqlx::query(
            "INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, ?, 1)",
        )
        .bind(season)
        .execute(&pool)
        .await
        .unwrap();
        for episode in 1..=*count {
            sqlx::query(
                "INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
                 VALUES (100, ?, ?, ?)",
            )
            .bind(season)
            .bind(episode)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
            id += 1;
        }
    }
    add_group(&pool, "all", "All", &[seasons.iter().sum()]).await;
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

/// Names whose episode is numbered from the first, in seasons split otherwise than TMDB's
/// ("Long_Show_-_S02E04_-_Title", seasons of 3, 4 and 5 here).
fn split_otherwise() -> Vec<String> {
    [(1, 1..=3), (2, 4..=7), (3, 8..=12)]
        .into_iter()
        .flat_map(|(season, episodes)| {
            episodes.map(move |e| {
                format!("Long_Shōw_(2007)/Season_{season:02}/Long_Shōw_-_S{season:02}E{e:02}_-_Long_Shōw.mkv")
            })
        })
        .collect()
}

#[tokio::test]
async fn episodes_numbered_from_the_first_in_seasons_split_otherwise_follow_any_order() {
    // TMDB's own seasons have 6, 3 and 3: "S02E04" is no episode of it, and its 4th is S01E04.
    let (pool, dir) = scanned(&split_otherwise(), &[6, 3, 3]).await;
    assert_eq!(file_seasons(&pool).await, vec![(1, 6), (2, 3), (3, 3)]);
    assert_eq!(numbered_as(&pool, "S01E02_").await, (Some(1), Some(2)));
    assert_eq!(numbered_as(&pool, "S02E04_").await, (Some(1), Some(4)));
    assert_eq!(numbered_as(&pool, "S03E10_").await, (Some(3), Some(1)));
    // A rescan keeps it, with nothing new to number.
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(numbered_as(&pool, "S02E04_").await, (Some(1), Some(4)));
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    // A switch to one season counts them through it, and a rescan keeps that too.
    choose(&pool, 100, Some("all"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 12)]);
    assert_eq!(numbered_as(&pool, "S03E10_").await, (Some(1), Some(10)));
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 12)]);
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    let holds: Vec<usize> = offered(&pool, 100)
        .await
        .unwrap()
        .into_iter()
        .map(|g| g.covered)
        .collect();
    assert_eq!(holds, vec![12]);
    // Back to TMDB's own order.
    choose(&pool, 100, None, ChosenBy::Admin, 60).await.unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 6), (2, 3), (3, 3)]);
    assert_eq!(numbered_as(&pool, "S02E04_").await, (Some(1), Some(4)));
}

#[tokio::test]
async fn a_real_episode_or_a_season_numbered_within_itself_is_never_counted_from_the_first() {
    // TMDB's own seasons have 3, 6 and 3: "S02E04" to "S02E06" are its episodes and stay so,
    // though S02E07 is counted from the first.
    let (pool, _dir) = scanned(&split_otherwise(), &[3, 6, 3]).await;
    assert_eq!(numbered_as(&pool, "S02E04_").await, (Some(2), Some(4)));
    assert_eq!(numbered_as(&pool, "S02E06_").await, (Some(2), Some(6)));
    assert_eq!(numbered_as(&pool, "S02E07_").await, (Some(2), Some(4)));
    // Seasons numbered within themselves ("S02E05" after "S01E12"), past TMDB's season 2: left
    // as named.
    let names: Vec<String> = (1..=12)
        .map(|e| format!("Long Anime/Long Anime - S01E{e:02}.mkv"))
        .chain((1..=5).map(|e| format!("Long Anime/Long Anime - S02E{e:02}.mkv")))
        .collect();
    let (pool, _dir) = scanned(&names, &[12, 3]).await;
    assert_eq!(numbered_as(&pool, "S02E05").await, (Some(2), Some(5)));
    assert_eq!(file_seasons(&pool).await, vec![(1, 12), (2, 5)]);
}

#[tokio::test]
async fn files_named_in_tmdbs_seasons_count_in_a_one_season_group_and_back() {
    // Two seasons of 12 on TMDB, files named by them; the series follows "All", one season of 24.
    let names: Vec<String> = (1..=2)
        .flat_map(|s| {
            (1..=12).map(move |e| format!("Short Anime/Short Anime - S{s:02}E{e:02}.mkv"))
        })
        .collect();
    let (pool, dir) = scanned(&names, &[12, 12]).await;
    choose(&pool, 100, Some("all"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    // Season 2's files are no episode of "All": recognised in TMDB's own seasons, they count
    // as the episodes they are.
    assert_eq!(file_seasons(&pool).await, vec![(1, 24)]);
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(1), Some(13)));
    assert_eq!(numbered_as(&pool, "S02E12").await, (Some(1), Some(24)));
    assert_eq!(numbered_as(&pool, "S01E05").await, (Some(1), Some(5)));
    // A scan keeps that, and numbering again changes nothing.
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(1), Some(13)));
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    // Back to TMDB's own: the names' seasons again.
    choose(&pool, 100, None, ChosenBy::Admin, 60).await.unwrap();
    assert_eq!(file_seasons(&pool).await, vec![(1, 12), (2, 12)]);
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(2), Some(1)));
}

#[tokio::test]
async fn a_title_in_the_name_places_a_file_no_numbering_fits() {
    // Named in a numbering Melete doesn't have (season 9); one of them with its title.
    let mut names: Vec<String> = (1..=10)
        .map(|e| format!("Long Anime/Long Anime - S01E{e:02}.mkv"))
        .collect();
    names.push("Long Anime/Long Anime - S09E04 - Journey of the 1017 Lanterns.mkv".to_owned());
    names.push("Long Anime/Long Anime - S09E05.mkv".to_owned());
    let (pool, _dir) = scanned(&names, &[10, 12, 8]).await;
    sqlx::query(
        "UPDATE tmdb_episodes SET name = 'Journey of the ' || tmdb_id || ' Lanterns';
         UPDATE tmdb_episodes SET name = 'Episode 3' WHERE tmdb_id = 1003;",
    )
    .execute(&pool)
    .await
    .unwrap();
    crate::library::absolute::number(&pool).await.unwrap();
    // The 17th episode is TMDB's S02E07.
    assert_eq!(
        numbered_as(&pool, "1017 Lanterns").await,
        (Some(2), Some(7))
    );
    // Without a title, and no numbering with a season 9: as the name says, in no order.
    assert_eq!(numbered_as(&pool, "S09E05").await, (Some(9), Some(5)));
    // In "All", the title still says which.
    choose(&pool, 100, Some("all"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    assert_eq!(
        numbered_as(&pool, "1017 Lanterns").await,
        (Some(1), Some(17))
    );
}

#[tokio::test]
async fn a_numbering_that_numbers_the_other_files_otherwise_isnt_used() {
    // TMDB lists one long season of 24, all on disk as S01E01 to S01E24, and a new episode named
    // S02E01 (the 25th, not listed yet). A group in two halves has a "season 2" too, but it would
    // make S01E13 to S01E24 no episodes at all: S02E01 isn't its 13th.
    let mut names: Vec<String> = (1..=24)
        .map(|e| format!("Long Anime/Long Anime - S01E{e:02}.mkv"))
        .collect();
    names.push("Long Anime/Long Anime - S02E01.mkv".to_owned());
    let (pool, _dir) = scanned(&names, &[24]).await;
    add_group(&pool, "halves", "Halves", &[12, 12]).await;
    crate::library::absolute::number(&pool).await.unwrap();
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(2), Some(1)));
    assert_eq!(numbered_as(&pool, "S01E13").await, (Some(1), Some(13)));
}

#[tokio::test]
async fn a_series_no_longer_matched_has_its_files_as_their_names_say() {
    let names: Vec<String> = (1..=2)
        .flat_map(|s| {
            (1..=12).map(move |e| format!("Short Anime/Short Anime - S{s:02}E{e:02}.mkv"))
        })
        .collect();
    let (pool, _dir) = scanned(&names, &[12, 12]).await;
    choose(&pool, 100, Some("all"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(1), Some(13)));
    sqlx::query("UPDATE series SET match_tmdb_id = NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 12);
    assert_eq!(numbered_as(&pool, "S02E01").await, (Some(2), Some(1)));
}
