//! Batches numbered from the first episode across seasons, taken for one season: only that
//! season's episodes come home, one copy of each.

use super::*;

/// A batch of Show's eight episodes (three in season 1, three in 2, two in 3), with its films
/// and specials, the first episode in both a BD and a CR copy.
const BATCH: &str = "[Group] Show (001-008+Movies+Specials) [BD+CR] [Dual Audio] [1080p][Batch]";

/// "Show" wanted, its episodes listed by TMDB, in the shows library; and the batch on the
/// seedbox, as Deluge lists it.
async fn batch(r: &Rig) -> String {
    sqlx::raw_sql(
        "INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (3, 2, 'Show', 'Show', 1);
         INSERT INTO wanted_series (id, tvdb_id, title, year, monitored, series_type, source,
                 added_at, library_id, series_id)
             VALUES (1, 1, 'Show', 2020, 1, 'anime', 'manual', 0, 2, 3);
         INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (50, 1, 'Show', 0);
         INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
             VALUES (50, 1, 1, 501), (50, 1, 2, 502), (50, 1, 3, 503), (50, 2, 1, 504),
                    (50, 2, 2, 505), (50, 2, 3, 506), (50, 3, 1, 507), (50, 3, 2, 508)",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let file = |folder: &str, name: &str| format!("{BATCH}/{folder}/[Group] Show {name}");
    r.seed(&[
        (&file("BD", "- 001 - Dawn.mkv"), data(300, 1)),
        (&file("BD", "- 001 - Dawn.en.ass"), b"BD subtitles".to_vec()),
        (&file("CR", "- 001 - Dawn.mkv"), data(200, 2)),
        (&file("CR", "- 001 - Dawn.en.ass"), b"CR subtitles".to_vec()),
        (&file("BD", "- 002 - Noon.mkv"), data(150, 3)),
        (&file("CR", "- 002 - Noon.mkv"), data(250, 4)),
        (&file("CR", "- 003 - Dusk.mkv"), data(100, 5)),
        (&file("BD", "- 004 - Night.mkv"), data(100, 6)),
        (&file("Movies", "Movie 01 - The Film.mkv"), data(500, 7)),
        // Numbered apart from the seasons: not season 1's first episode, however large.
        (&file("Specials", "- 01 - A Special.mkv"), data(900, 8)),
        (
            &file("Specials", "- Special 02 - Another.mkv"),
            data(900, 9),
        ),
    ])
}

/// What's in Show's season 1 folder, with each file's size.
fn season_one(r: &Rig) -> Vec<(String, u64)> {
    let dir = r.local.path().join("shows/Show/Season 01");
    let mut found: Vec<(String, u64)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let size = e.metadata().unwrap().len();
            (e.file_name().to_string_lossy().into_owned(), size)
        })
        .collect();
    found.sort();
    found
}

/// Season 1 alone came home, one copy of each episode: the larger, with its subtitles.
fn only_season_one(r: &Rig) {
    assert_eq!(
        season_one(r),
        [
            ("[Group] Show - 001 - Dawn.en.ass".to_owned(), 12),
            ("[Group] Show - 001 - Dawn.mkv".to_owned(), 300),
            ("[Group] Show - 002 - Noon.mkv".to_owned(), 250),
            ("[Group] Show - 003 - Dusk.mkv".to_owned(), 100),
        ]
    );
    let subtitles = std::fs::read(
        r.local
            .path()
            .join("shows/Show/Season 01/[Group] Show - 001 - Dawn.en.ass"),
    )
    .unwrap();
    assert_eq!(subtitles, b"BD subtitles", "the kept copy's own");
    let shows: Vec<String> = std::fs::read_dir(r.local.path().join("shows/Show"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(shows, ["Season 01"], "films and specials stay behind");
}

#[tokio::test]
async fn a_batch_across_seasons_brings_home_one_copy_of_each_of_its_seasons_episodes() {
    let r = rig().await;
    let files = batch(&r).await;
    // Grabbed from a season 1 search by hand: no episodes noted.
    let id = r
        .download(None, Some((1, 1)), "/home/user/Completed", &files)
        .await;
    sqlx::query("UPDATE downloads SET title = ? WHERE id = ?")
        .bind(BATCH)
        .bind(id)
        .execute(&r.pool)
        .await
        .unwrap();
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    only_season_one(&r);
}

#[tokio::test]
async fn a_batch_that_failed_on_its_copies_names_comes_home_when_tried_again() {
    let r = rig().await;
    let files = batch(&r).await;
    // As an earlier version left it: failed on the clash of its copies' names, its files and
    // where Deluge keeps them noted, its release not blocklisted.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             save_path, files, message, added_at, updated_at, completed_at)
         VALUES (lower(hex(randomblob(20))), ?, 1, 1, '{}', 'failed', '/home/user/Completed', ?,
             'two of its files are named [Group] Show - 001 - Dawn.mkv', 0, 0, 0)
         RETURNING id",
    )
    .bind(BATCH)
    .bind(&files)
    .fetch_one(&r.pool)
    .await
    .unwrap();
    assert!(matches!(
        crate::downloads::retryable(&r.pool, id).await.unwrap(),
        Ok(crate::downloads::Retryable {
            in_deluge: true,
            ..
        })
    ));
    assert!(crate::downloads::retry(&r.pool, id).await.unwrap());
    assert_eq!(
        r.state(id).await,
        (
            "completed".to_owned(),
            Some(crate::downloads::TRYING_AGAIN.to_owned()),
            None,
            0
        )
    );
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    only_season_one(&r);
}
