//! Packs named for several seasons ("S01+02"), with a folder for each season: each folder's
//! numbering is told by exact fit, its season's own or counted from the series' first
//! episode, and without season folders nothing numbered alike is guessed.

use super::*;

const PACK: &str =
    "[Anime Time] Dr Stone S01+02 [Dual Audio][BD][1080p][HEVC 10bit x265][AAC][Eng Sub] [Batch]";
const SHOW_PACK: &str = "[Group] Show S01+S02 [BD 1080p]";

/// `title` wanted, TMDB listing `counts[i]` episodes in season i + 1, in the shows library;
/// and a completed download of `pack` holding `files`, taken for `season` (and `episodes` of
/// it, when given).
pub(super) async fn pack(
    r: &Rig,
    (title, counts): (&str, &[i64]),
    (pack, files): (&str, &[(String, Vec<u8>)]),
    season: i64,
    episodes: Option<&str>,
) -> i64 {
    sqlx::query(
        "INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
         VALUES (3, 2, ?1, ?1, 1)",
    )
    .bind(title)
    .execute(&r.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO wanted_series (id, tvdb_id, title, year, monitored, series_type, source,
             added_at, library_id, series_id)
         VALUES (1, 1, ?, 2019, 1, 'anime', 'manual', 0, 2, 3)",
    )
    .bind(title)
    .execute(&r.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (50, 1, ?, 0)",
    )
    .bind(title)
    .execute(&r.pool)
    .await
    .unwrap();
    for (season, &count) in (1..).zip(counts) {
        for episode in 1..=count {
            sqlx::query(
                "INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
                 VALUES (50, ?, ?, ?)",
            )
            .bind(season)
            .bind(episode)
            .bind(season * 100 + episode)
            .execute(&r.pool)
            .await
            .unwrap();
        }
    }
    let files: Vec<(&str, Vec<u8>)> = files
        .iter()
        .map(|(path, data)| (path.as_str(), data.clone()))
        .collect();
    let listed = r.seed(&files);
    let id = r
        .download(None, Some((1, season)), "/home/user/Completed", &listed)
        .await;
    sqlx::query("UPDATE downloads SET title = ?, episodes = ? WHERE id = ?")
        .bind(pack)
        .bind(episodes)
        .bind(id)
        .execute(&r.pool)
        .await
        .unwrap();
    id
}

/// Dr Stone: 24 episodes in season 1, 11 in season 2.
const DR_STONE: (&str, &[i64]) = ("Dr Stone", &[24, 11]);

/// Season 1's 24 episodes in `first`, season 2's 11 in `second`, each numbered from 01 and
/// named alike; season 2's copies the larger, and each file's bytes its own.
fn seasons_in(first: &str, second: &str) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for (folder, count, size) in [(first, 24, 100), (second, 11, 200)] {
        for episode in 1..=count {
            files.push((
                format!("{PACK}/{folder}/Dr Stone - {episode:02}.mkv"),
                data(size, episode),
            ));
        }
    }
    files
}

/// Show's files in `folder`, numbered `numbers`, each `size` bytes.
fn numbered(
    folder: &str,
    numbers: std::ops::RangeInclusive<u8>,
    size: usize,
) -> Vec<(String, Vec<u8>)> {
    numbers
        .map(|n| {
            (
                format!("{SHOW_PACK}/{folder}/Show - {n:02}.mkv"),
                data(size, n),
            )
        })
        .collect()
}

/// The names and sizes in `title`'s folder for `season`; none when there's no such folder.
pub(super) fn season_folder(r: &Rig, title: &str, season: &str) -> Vec<(String, u64)> {
    let dir = r.local.path().join("shows").join(title).join(season);
    let mut found: Vec<(String, u64)> = std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| {
                let e = e.unwrap();
                let size = e.metadata().unwrap().len();
                (e.file_name().to_string_lossy().into_owned(), size)
            })
            .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// `title`'s files numbered `numbers`, as brought home: their names, each of `size` bytes.
fn named(title: &str, numbers: std::ops::RangeInclusive<u8>, size: u64) -> Vec<(String, u64)> {
    numbers
        .map(|n| (format!("{title} - {n:02}.mkv"), size))
        .collect()
}

#[tokio::test]
async fn a_pack_of_two_seasons_numbered_alike_brings_home_the_first_from_its_folder() {
    let r = rig().await;
    let files = seasons_in("Season 1", "Season 2");
    let id = pack(&r, DR_STONE, (PACK, &files), 1, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        season_folder(&r, "Dr Stone", "Season 01"),
        named("Dr Stone", 1..=24, 100)
    );
    assert!(
        season_folder(&r, "Dr Stone", "Season 02").is_empty(),
        "season 2 stays behind"
    );
    let first = std::fs::read(
        r.local
            .path()
            .join("shows/Dr Stone/Season 01/Dr Stone - 01.mkv"),
    )
    .unwrap();
    assert_eq!(first, data(100, 1), "season 1's own first episode");
}

#[tokio::test]
async fn a_pack_of_two_seasons_numbered_alike_brings_home_the_second_from_its_folder() {
    let r = rig().await;
    let files = seasons_in("Season 1", "Season 2");
    // Taken for S2E01 to S2E11: its own numbers, not the series' (season 1's 1 to 11).
    let all = serde_json::to_string(&(1..=11).collect::<Vec<i64>>()).unwrap();
    let id = pack(&r, DR_STONE, (PACK, &files), 2, Some(&all)).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        season_folder(&r, "Dr Stone", "Season 02"),
        named("Dr Stone", 1..=11, 200)
    );
    assert!(
        season_folder(&r, "Dr Stone", "Season 01").is_empty(),
        "season 1 stays behind"
    );
}

#[tokio::test]
async fn season_folders_named_as_releases_say_which_season_a_file_is() {
    let r = rig().await;
    let files = seasons_in(
        "[Group] Dr Stone S1 [BD 1080p]",
        "[Group] Dr Stone S2 [BD 1080p]",
    );
    let id = pack(&r, DR_STONE, (PACK, &files), 2, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        season_folder(&r, "Dr Stone", "Season 02"),
        named("Dr Stone", 1..=11, 200)
    );
}

#[tokio::test]
async fn a_season_folder_numbered_from_the_series_first_episode_comes_home_as_its_own() {
    let r = rig().await;
    // 12 episodes in each season; season 2's folder carries 13 to 24.
    let files = [
        numbered("Show S1", 1..=12, 100),
        numbered("Show S2", 13..=24, 200),
    ]
    .concat();
    // Taken for S2E01 to S2E12: the series' 13 to 24, not season 2's own (it has no 13).
    let all = serde_json::to_string(&(1..=12).collect::<Vec<i64>>()).unwrap();
    let id = pack(&r, ("Show", &[12, 12]), (SHOW_PACK, &files), 2, Some(&all)).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        season_folder(&r, "Show", "Season 02"),
        named("Show", 13..=24, 200)
    );
}

#[tokio::test]
async fn a_season_folder_whose_numbers_fit_both_numberings_stays_behind() {
    let r = rig().await;
    // Season 2 has 24: its folder's 13 to 24 could be its own 13 to 24 or its 1 to 12.
    let files = [
        numbered("Show S1", 1..=12, 100),
        numbered("Show S2", 13..=24, 200),
    ]
    .concat();
    let id = pack(&r, ("Show", &[12, 24]), (SHOW_PACK, &files), 2, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!((state.as_str(), destination), ("failed", None));
    assert_eq!(
        message.as_deref(),
        Some(
            "it holds several seasons, and none of its files can be told to be an episode of \
             season 2, the one it was taken for: the numbers in its folder [Group] Show S01+S02 \
             [BD 1080p]/Show S2 could be season 2's own or counted from the series' first episode"
        )
    );
    assert!(!r.local.path().join("shows/Show/Season 02").exists());
}

#[tokio::test]
async fn a_season_folder_whose_numbers_fit_neither_numbering_stays_behind() {
    let r = rig().await;
    // Past season 2's 12 and past the series' 24.
    let files = [
        numbered("Show S1", 1..=12, 100),
        numbered("Show S2", 30..=32, 200),
    ]
    .concat();
    let id = pack(&r, ("Show", &[12, 12]), (SHOW_PACK, &files), 2, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!((state.as_str(), destination), ("failed", None));
    assert_eq!(
        message.as_deref(),
        Some(
            "it holds several seasons, and none of its files can be told to be an episode of \
             season 2, the one it was taken for: the numbers in its folder [Group] Show S01+S02 \
             [BD 1080p]/Show S2 are neither season 2's own nor counted from the series' first \
             episode"
        )
    );
}

#[tokio::test]
async fn a_pack_of_two_seasons_numbered_alike_without_season_folders_brings_nothing_home() {
    let r = rig().await;
    // Season 2 named for its own title: nothing says which season either folder is.
    let files = seasons_in("Dr Stone", "Dr Stone Stone Wars");
    let id = pack(&r, DR_STONE, (PACK, &files), 1, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!((state.as_str(), destination), ("failed", None));
    assert_eq!(
        message.as_deref(),
        Some(
            "it holds several seasons, and none of its files can be told to be an episode of \
             season 1, the one it was taken for"
        )
    );
    assert!(!r.local.path().join("shows/Dr Stone/Season 01").exists());
}
