//! Packs named for several seasons ("S01+02") whose seasons are each numbered from their own
//! first episode: a season's folder says which season a file is, and without one nothing
//! numbered alike is guessed.

use super::*;

const PACK: &str =
    "[Anime Time] Dr Stone S01+02 [Dual Audio][BD][1080p][HEVC 10bit x265][AAC][Eng Sub] [Batch]";

/// "Dr Stone" wanted, TMDB listing 24 episodes in season 1 and 11 in season 2, in the shows
/// library; and a completed download of `PACK` holding `files`, taken for `season`.
async fn pack(r: &Rig, files: &[(String, Vec<u8>)], season: i64) -> i64 {
    sqlx::raw_sql(
        "INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (3, 2, 'Dr Stone', 'Dr Stone', 1);
         INSERT INTO wanted_series (id, tvdb_id, title, year, monitored, series_type, source,
                 added_at, library_id, series_id)
             VALUES (1, 1, 'Dr Stone', 2019, 1, 'anime', 'manual', 0, 2, 3);
         INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at)
             VALUES (50, 1, 'Dr Stone', 0)",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    for (season, count) in [(1, 24), (2, 11)] {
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
    sqlx::query("UPDATE downloads SET title = ? WHERE id = ?")
        .bind(PACK)
        .bind(id)
        .execute(&r.pool)
        .await
        .unwrap();
    id
}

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

/// The names and sizes in Dr Stone's folder for `season`; none when there's no such folder.
fn season_folder(r: &Rig, season: &str) -> Vec<(String, u64)> {
    let dir = r.local.path().join("shows/Dr Stone").join(season);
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

/// Episodes 1 to `count`, as brought home: their names, each of `size` bytes.
fn episodes(count: u8, size: u64) -> Vec<(String, u64)> {
    (1..=count)
        .map(|episode| (format!("Dr Stone - {episode:02}.mkv"), size))
        .collect()
}

#[tokio::test]
async fn a_pack_of_two_seasons_numbered_alike_brings_home_the_first_from_its_folder() {
    let r = rig().await;
    let id = pack(&r, &seasons_in("Season 1", "Season 2"), 1).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(season_folder(&r, "Season 01"), episodes(24, 100));
    assert!(
        season_folder(&r, "Season 02").is_empty(),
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
    let id = pack(&r, &seasons_in("Season 1", "Season 2"), 2).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(season_folder(&r, "Season 02"), episodes(11, 200));
    assert!(
        season_folder(&r, "Season 01").is_empty(),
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
    let id = pack(&r, &files, 2).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(season_folder(&r, "Season 02"), episodes(11, 200));
}

#[tokio::test]
async fn a_pack_of_two_seasons_numbered_alike_without_season_folders_brings_nothing_home() {
    let r = rig().await;
    // Season 2 named for its own title: nothing says which season either folder is.
    let id = pack(&r, &seasons_in("Dr Stone", "Dr Stone Stone Wars"), 1).await;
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
