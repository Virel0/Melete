//! A show in the library in several numberings at once, some files named by season and episode
//! in a numbering other than the order followed, with their episode titles: a file whose title is
//! another episode's than its numbers make it is that episode, or none of the order's, never the
//! one its numbers say.

use super::*;
use crate::library::{Library, LibraryKind, scan};

/// TMDB's titles for "Ninja Show"'s 15 episodes, TMDB ids 1001 to 1015.
const TITLES: [&str; 15] = [
    "Enter: The Young Ninja!",
    "My Name Is Kenta!",
    "Two Rivals: Friends or Foes?",
    "Copy vs. Copy: Mine Are Better!",
    "Surviving the Cut! Together Again!",
    "The Final Rounds Begin",
    "A Promise Kept Again",
    "The Long Road Home",
    "Focal Point: The Mark of the Tree",
    "An Impossible Choice: The Pain Within",
    "The Thousand Year Tree",
    "Lost in the Forest Again",
    "A Night Without Stars",
    "The Last Lesson Learned",
    "Into the Next Era",
];

/// The library: the first three episodes named S01E01 to S01E03 with their titles, then two
/// named in a numbering whose season 2 goes on from season 1's three ("S02E04", "S02E05": the
/// 4th and 5th, as their titles say); the 9th numbered from the first ("- 009 -") and named by
/// a season 3 counting from the first ("S03E09"), both with its title; and two names of TMDB's
/// season 2 with no title, or one that's no episode's.
const FILES: [&str; 9] = [
    "Ninja_Show_-_S01E01_-_Enter_The_Young_Ninja!.mkv",
    "Ninja_Show_-_S01E02_-_My_Name_Is_Kenta!.mkv",
    "Ninja_Show_-_S01E03_-_Two_Rivals_Friends_Or_Foes.mkv",
    "Ninja_Show_-_S02E04_-_Copy_vs_Copy_Mine_Are_Better!.mkv",
    "Ninja_Show_-_S02E05_-_Surviving_The_Cut_Together_Again!.mkv",
    "[Group] Ninja Show - 009 - Focal Point The Mark of the Tree.mkv",
    "Ninja_Show_-_S03E09_-_Focal_Point_The_Mark_Of_The_Tree.mkv",
    "Ninja Show - S02E06.mkv",
    "Ninja Show - S02E07 - Something Else Entirely.mkv",
];

/// "Ninja Show" scanned from [`FILES`] and matched to TMDB 100, whose own seasons have
/// `seasons` episodes titled [`TITLES`]; numbered. Returns the pool and the folder.
async fn ninja_show(seasons: &[i64]) -> (SqlitePool, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Ninja Show")).unwrap();
    for name in FILES {
        std::fs::write(dir.path().join("Ninja Show").join(name), b"x").unwrap();
    }
    let pool = crate::db::open_in_memory().await;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', ?)")
        .bind(dir.path().to_string_lossy().into_owned())
        .execute(&pool)
        .await
        .unwrap();
    scan(&pool, &library(&dir)).await.unwrap();
    sqlx::query(
        "INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (100, 200, 'Ninja Show', 10);
         UPDATE series SET match_tmdb_id = 100;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut titles = TITLES.iter().zip(1001..);
    for (season, count) in (1..).zip(seasons) {
        for (episode, (title, id)) in (1..=*count).zip(titles.by_ref()) {
            sqlx::query(
                "INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, name)
                 VALUES (100, ?, ?, ?, ?)",
            )
            .bind(season)
            .bind(episode)
            .bind(id)
            .bind(title)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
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

/// Each of [`FILES`]' season and episode, in that order.
async fn numbers(pool: &SqlitePool) -> Vec<(Option<i64>, Option<i64>)> {
    let mut out = Vec::new();
    for name in FILES {
        let row: (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT season, episode FROM media_files WHERE rel_path = 'Ninja Show/' || ?",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap();
        out.push(row);
    }
    out
}

/// In the order followed, seasons of 5 and 10: the 4th and 5th are S01E04 and S01E05, the 9th is
/// S02E04.
const FOLLOWED: [(Option<i64>, Option<i64>); 9] = [
    (Some(1), Some(1)),
    (Some(1), Some(2)),
    (Some(1), Some(3)),
    // Not S02E04 (the 9th) and S02E05 (the 10th), as their numbers would make them.
    (Some(1), Some(4)),
    (Some(1), Some(5)),
    (Some(2), Some(4)),
    (Some(2), Some(4)),
    // No title, and a title that's no episode's: as their names say.
    (Some(2), Some(6)),
    (Some(2), Some(7)),
];

#[tokio::test]
async fn a_file_titled_as_another_episode_is_that_one_not_the_one_its_numbers_say() {
    let (pool, dir) = ninja_show(&[5, 10]).await;
    assert_eq!(numbers(&pool).await, FOLLOWED);
    // A scan reads the names again and keeps where their titles put them.
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(numbers(&pool).await, FOLLOWED);
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
}

#[tokio::test]
async fn under_a_group_a_file_titled_as_another_episode_is_that_one() {
    // TMDB's own order is one season; the group followed splits it 5 and 10.
    let (pool, dir) = ninja_show(&[15]).await;
    add_group(&pool, "parts", "Parts", &[5, 10]).await;
    choose(&pool, 100, Some("parts"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    assert_eq!(numbers(&pool).await, FOLLOWED);
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    assert_eq!(numbers(&pool).await, FOLLOWED);
}

#[tokio::test]
async fn a_file_titled_as_an_episode_the_order_leaves_out_is_in_none() {
    let (pool, dir) = ninja_show(&[5, 10]).await;
    // A group that leaves the 4th out: the 5th is its S01E04, the 9th its S02E04 still.
    sqlx::query(
        "INSERT INTO tmdb_episode_groups (id, series_tmdb_id, name, kind, fetched_at)
             VALUES ('short', 100, 'Short', 6, 10);
         INSERT INTO tmdb_episode_group_episodes (group_id, season, episode, episode_tmdb_id)
             VALUES ('short', 1, 1, 1001), ('short', 1, 2, 1002), ('short', 1, 3, 1003),
                    ('short', 1, 4, 1005);
         INSERT INTO tmdb_episode_group_episodes (group_id, season, episode, episode_tmdb_id)
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10)
             SELECT 'short', 2, i, 1005 + i FROM n;",
    )
    .execute(&pool)
    .await
    .unwrap();
    choose(&pool, 100, Some("short"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    let mut expected = FOLLOWED;
    expected[3] = (None, None);
    expected[4] = (Some(1), Some(4));
    // Numbered from the first with no title to go by: counted through the group's 14.
    expected[5] = (Some(2), Some(5));
    assert_eq!(numbers(&pool).await, expected);
    // Its name's numbers don't come back with a scan.
    scan(&pool, &library(&dir)).await.unwrap();
    assert_eq!(numbers(&pool).await, expected);
    assert_eq!(crate::library::absolute::number(&pool).await.unwrap(), 0);
    // Back to TMDB's own order, where the 4th is S01E04 again.
    choose(&pool, 100, None, ChosenBy::Admin, 60).await.unwrap();
    assert_eq!(numbers(&pool).await, FOLLOWED);
}
