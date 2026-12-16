//! Parts of a season ("Season 2 Part 1"): each grabbed for its own part, never as the whole
//! season, and never beside a pack of the whole season.

use super::*;

const PART_ONE: &str = "Some.Anime.S02.Part.1.1080p.BluRay.x264-GRP";
const PART_TWO: &str = "Some.Anime.S02.Part.2.1080p.BluRay.x264-GRP";
const WHOLE: &str = "Some.Anime.S02.1080p.BluRay.x264-GRP";

fn season_two() -> Target {
    Target::Series {
        id: 1,
        season: 2,
        episode: None,
    }
}

/// The releases a sync of `feed` grabs, in order.
async fn synced(feed: &[&str]) -> Vec<String> {
    let pool = setup().await;
    let (pipeline, _fake) = some_anime(&pool, &[], feed).await;
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    assert!(
        view.grabbed.iter().all(|g| g.download_id.is_some()),
        "{:?}",
        view.grabbed
    );
    view.grabbed.into_iter().map(|g| g.title).collect()
}

#[tokio::test]
async fn a_sync_grabs_each_part_of_a_season() {
    assert_eq!(synced(&[PART_TWO, PART_ONE]).await, [PART_TWO, PART_ONE]);
}

#[tokio::test]
async fn a_part_is_never_grabbed_beside_a_pack_of_the_whole_season() {
    // A part first: the season's other parts, and not the whole season's pack.
    assert_eq!(
        synced(&[PART_ONE, WHOLE, PART_TWO]).await,
        [PART_ONE, PART_TWO]
    );
    // The whole season's pack first: it alone.
    assert_eq!(synced(&[WHOLE, PART_ONE, PART_TWO]).await, [WHOLE]);
}

/// How `title` may be grabbed for season 2, judged by `decision`.
async fn kind(
    pool: &SqlitePool,
    title: &str,
    decision: &serde_json::Value,
) -> Result<Kind, String> {
    let wanted = search::load_wanted(pool, season_two())
        .await
        .unwrap()
        .unwrap();
    grab_kind(pool, season_two(), &wanted, title, decision)
        .await
        .unwrap()
}

/// A download of `title` for season 2 in `state`.
async fn download(pool: &SqlitePool, title: &str, state: &str) {
    sqlx::query(
        "INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at)
         VALUES (lower(hex(randomblob(20))), ?, 1, 2, '{}', ?, 0, 0)",
    )
    .bind(title)
    .bind(state)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_part_is_new_beside_another_on_its_way_and_held_up_by_its_own() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(&pool, &[], &[]).await;
    sqlx::query("UPDATE tmdb_episodes SET air_date = '2020-01-01'")
        .execute(&pool)
        .await
        .unwrap();
    let none = serde_json::json!({});
    download(&pool, PART_ONE, "downloading").await;
    assert!(matches!(kind(&pool, PART_TWO, &none).await, Ok(Kind::New)));
    let why = kind(&pool, "Some.Anime.S02.Part.1.2160p.WEB.h265-GRP", &none)
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "part 1 of season 2 is on its way already or not yet in the library"
    );
    // A pack of the whole season on its way holds up every part.
    download(&pool, WHOLE, "downloading").await;
    let why = kind(&pool, PART_TWO, &none).await.unwrap_err();
    assert_eq!(
        why,
        "a download for the whole season is on its way or not yet in the library"
    );
}

/// Some Anime with `files` on disk, `title` searched for season 2: its title and decision.
async fn searched(pool: &SqlitePool, files: &[(i64, i64, &str)], title: &str) -> serde_json::Value {
    let (_pipeline, _fake) = some_anime(pool, files, &[title]).await;
    sqlx::query("UPDATE tmdb_episodes SET air_date = '2020-01-01'")
        .execute(pool)
        .await
        .unwrap();
    let client = torznab::Client::new().unwrap();
    let search_id = search::search(pool, &client, None, season_two())
        .await
        .unwrap()
        .unwrap();
    let (decision, accepted): (String, bool) = sqlx::query_as(
        "SELECT decision, accepted FROM release_decisions WHERE search_id = ? AND title = ?",
    )
    .bind(search_id)
    .bind(title)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(accepted, "{decision}");
    serde_json::from_str(&decision).unwrap()
}

#[tokio::test]
async fn a_part_beside_files_on_disk_takes_missing_episodes_and_replaces_none() {
    let pool = setup().await;
    let worse = "Some.Anime.S02E06.720p.HDTV.x264-GRP.mkv";
    let decision = searched(&pool, &[(2, 6, worse)], PART_ONE).await;
    let Ok(Kind::Part(part)) = kind(&pool, PART_ONE, &decision).await else {
        panic!("not taken in part");
    };
    // Which episodes it holds its name doesn't say: S02E06 may be in the other part.
    let missing: Vec<i64> = (1..=23).filter(|e| *e != 6).collect();
    assert_eq!(part.episodes, missing);
    assert!(part.replaces.is_empty(), "{:?}", part.replaces);
}

#[tokio::test]
async fn the_same_part_brought_in_before_is_upgraded_only_for_its_own_episodes() {
    let pool = setup().await;
    let better = "Some.Anime.S02.Part.1.2160p.BluRay.REMUX.HEVC-GRP";
    let files: Vec<(i64, i64, String)> = [1, 2, 3, 10]
        .into_iter()
        .map(|e| (2, e, format!("Some.Anime.S02E{e:02}.480p.WEB.x264-GRP.mkv")))
        .collect();
    let files: Vec<(i64, i64, &str)> = files.iter().map(|(s, e, n)| (*s, *e, n.as_str())).collect();
    let decision = searched(&pool, &files, better).await;
    // Part 1 brought episodes 1 to 3 home, and has settled since; episode 10 came otherwise.
    download(&pool, PART_ONE, "imported").await;
    sqlx::query(
        "UPDATE libraries SET last_scan_at = 10;
         UPDATE downloads SET placed = json_array('/a/Some Anime/Some.Anime.S02E01.480p.WEB.x264-GRP.mkv',
             '/a/Some Anime/Some.Anime.S02E02.480p.WEB.x264-GRP.mkv',
             '/a/Some Anime/Some.Anime.S02E03.480p.WEB.x264-GRP.mkv')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let Ok(Kind::Part(part)) = kind(&pool, better, &decision).await else {
        panic!("not taken in part");
    };
    assert_eq!(part.episodes, [1, 2, 3]);
    let replaced: Vec<Option<i64>> = part.replaces.iter().map(|r| r.episode).collect();
    assert_eq!(replaced, [Some(1), Some(2), Some(3)]);
}
