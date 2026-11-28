//! Season packs taken in part by an RSS sync.

use super::*;

#[tokio::test]
async fn a_pack_leaves_out_what_is_on_disk_or_on_its_way() {
    let pool = setup().await;
    let pack = "Some.Anime.S02.1080p.BluRay.x264-GRP";
    let (pipeline, _fake) = some_anime(
        &pool,
        &[(2, 6, "Some.Anime.S02E06.2160p.BluRay.REMUX.HEVC-GRP.mkv")],
        &[pack],
    )
    .await;
    // S02E07 is on its way.
    sqlx::query(
        "UPDATE tmdb_episodes SET air_date = '2020-01-01';
         INSERT INTO downloads (infohash, title, wanted_series_id, season, episode, decision,
             state, added_at, updated_at)
         VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', '[SubsPlease] Some Anime - 31', 1,
             2, 7, '{}', 'downloading', 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    let grabbed: Vec<(&str, bool, bool)> = view
        .grabbed
        .iter()
        .map(|g| (g.title.as_str(), g.upgrade, g.download_id.is_some()))
        .collect();
    assert_eq!(grabbed, [(pack, false, true)]);
    let (episode, episodes, replaces): (Option<i64>, String, String) =
        sqlx::query_as("SELECT episode, episodes, replaces FROM downloads WHERE title = ?")
            .bind(pack)
            .fetch_one(&pool)
            .await
            .unwrap();
    let episodes: Vec<i64> = serde_json::from_str(&episodes).unwrap();
    let expected: Vec<i64> = (1..=23).filter(|e| ![6, 7].contains(e)).collect();
    assert_eq!((episode, episodes, replaces), (None, expected, "[]".into()));
}

#[tokio::test]
async fn a_pack_taken_in_part_holds_up_only_its_own_episodes() {
    let pool = setup().await;
    let (pipeline, _fake) = some_anime(
        &pool,
        &[],
        &[
            "[SubsPlease] Some Anime - 25 (1080p) [ABCD1234].mkv",
            "[SubsPlease] Some Anime - 31 (1080p) [ABCD1234].mkv",
        ],
    )
    .await;
    // A pack of season 2 is on its way for its first episodes only.
    sqlx::query(
        "INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, episodes)
         VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S02.1080p.BluRay', 1, 2,
             '{}', 'downloading', 0, 0, '[1, 2, 3]')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    // The 25th is S02E01, on its way; the 31st, S02E07, isn't.
    let titles: Vec<&str> = view.grabbed.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        ["[SubsPlease] Some Anime - 31 (1080p) [ABCD1234].mkv"]
    );
}

#[tokio::test]
async fn a_pack_isnt_taken_in_part_without_the_seasons_episode_list() {
    let pool = setup().await;
    let pack = "Some.Anime.S02.1080p.BluRay.x264-GRP";
    let (pipeline, _fake) = some_anime(
        &pool,
        &[(2, 6, "Some.Anime.S02E06.2160p.BluRay.REMUX.HEVC-GRP.mkv")],
        &[pack],
    )
    .await;
    // TMDB lists the episodes but no air dates: which have aired isn't known.
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    assert!(view.grabbed.is_empty(), "{:?}", view.grabbed);
    let wanted = search::load_wanted(
        &pool,
        Target::Series {
            id: 1,
            season: 2,
            episode: None,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let target = Target::Series {
        id: 1,
        season: 2,
        episode: None,
    };
    let why = grab_kind(&pool, target, &wanted, pack, &serde_json::json!({}))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(
        why,
        "season 2's episode list isn't known, so which of its episodes are missing can't be told"
    );
}

/// What a pack of season 2 would be taken for, or why not.
async fn part_for_season_two(pool: &SqlitePool) -> Result<Vec<i64>, String> {
    let target = Target::Series {
        id: 1,
        season: 2,
        episode: None,
    };
    let wanted = search::load_wanted(pool, target).await.unwrap().unwrap();
    let pack = "Some.Anime.S02.1080p.BluRay.x264-GRP";
    match grab_kind(pool, target, &wanted, pack, &serde_json::json!({}))
        .await
        .unwrap()
    {
        Ok(Kind::Part(part)) => Ok(part.episodes),
        Ok(other) => panic!("{other:?}"),
        Err(why) => Err(why),
    }
}

#[tokio::test]
async fn a_pack_leaves_out_every_episode_of_a_release_on_its_way() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(
        &pool,
        &[(2, 1, "Some.Anime.S02E01.2160p.BluRay.REMUX.HEVC-GRP.mkv")],
        &[],
    )
    .await;
    // A double episode on its way, recorded by its first episode.
    sqlx::query(
        "UPDATE tmdb_episodes SET air_date = '2020-01-01';
         INSERT INTO downloads (infohash, title, wanted_series_id, season, episode, decision,
             state, added_at, updated_at)
         VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S02E05E06.1080p.WEB', 1,
             2, 5, '{}', 'downloading', 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let expected: Vec<i64> = (2..=23).filter(|e| ![5, 6].contains(e)).collect();
    assert_eq!(part_for_season_two(&pool).await, Ok(expected));
}

#[tokio::test]
async fn a_pack_recorded_for_another_season_doesnt_hold_this_one_up() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(
        &pool,
        &[(2, 1, "Some.Anime.S02E01.2160p.BluRay.REMUX.HEVC-GRP.mkv")],
        &[],
    )
    .await;
    // Taken whole for season 1, which it was searched for and is brought home as: it names
    // season 2 too, but won't bring it.
    sqlx::query(
        "UPDATE tmdb_episodes SET air_date = '2020-01-01';
         INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at)
         VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S01-S02.1080p.BluRay',
             1, 1, '{}', 'downloading', 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(part_for_season_two(&pool).await, Ok((2..=23).collect()));
}

#[tokio::test]
async fn only_a_seasons_download_names_the_episodes_it_was_taken_for() {
    let pool = setup().await;
    some_anime(&pool, &[], &[]).await;
    let insert = |season: Option<i64>, episode: Option<i64>, episodes: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO downloads (infohash, title, wanted_series_id, season, episode,
                     decision, state, added_at, updated_at, episodes)
                 VALUES (lower(hex(randomblob(20))), 'Some.Anime.S02', 1, ?, ?, '{}',
                     'downloading', 0, 0, ?)",
            )
            .bind(season)
            .bind(episode)
            .bind(episodes)
            .execute(&pool)
            .await
            .is_ok()
        }
    };
    assert!(insert(Some(2), None, "[1,2]").await);
    assert!(insert(Some(2), None, "[1, 2, 3]").await);
    for bad in ["[]", "[\"1\"]", "[1.5]", "[[1]]", "[-1]", "{\"a\": 1}", "1"] {
        assert!(!insert(Some(2), None, bad).await, "{bad}");
    }
    assert!(!insert(Some(2), Some(1), "[1]").await, "one episode");
    assert!(!insert(None, None, "[1]").await, "no season");
}

/// What a sync's search for season 2 would take of `pack`: its episodes, and its other seasons'.
async fn parts_for_season_two(pool: &SqlitePool, pack: &str) -> (Vec<i64>, Vec<(i64, Vec<i64>)>) {
    let target = Target::Series {
        id: 1,
        season: 2,
        episode: None,
    };
    let wanted = search::load_wanted(pool, target).await.unwrap().unwrap();
    match grab_kind(pool, target, &wanted, pack, &serde_json::json!({}))
        .await
        .unwrap()
    {
        Ok(Kind::Part(part)) => (part.episodes, part.others),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_pack_of_several_seasons_is_taken_for_every_monitored_season_it_adds_to() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(&pool, &[], &[]).await;
    sqlx::query("UPDATE tmdb_episodes SET air_date = '2020-01-01'")
        .execute(&pool)
        .await
        .unwrap();
    let season_one: Vec<i64> = sqlx::query_scalar(
        "SELECT episode FROM episodes_in_order WHERE season = 1 ORDER BY episode",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(!season_one.is_empty());
    // Nothing of either season here: both, so one download brings them home.
    let (episodes, others) = parts_for_season_two(&pool, "Some.Anime.S01-S02.1080p.BluRay").await;
    assert_eq!(episodes, (1..=23).collect::<Vec<i64>>());
    assert_eq!(others, [(1, season_one)]);
    // Season 1 not monitored: left out.
    sqlx::query(
        "INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (1, 1, 0)
         ON CONFLICT DO UPDATE SET monitored = 0",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, others) = parts_for_season_two(&pool, "Some.Anime.S01-S02.1080p.BluRay").await;
    assert!(others.is_empty(), "{others:?}");
}

#[tokio::test]
async fn a_pack_of_several_seasons_on_its_way_holds_up_each_season_it_brings() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(
        &pool,
        &[(2, 1, "Some.Anime.S02E01.2160p.BluRay.REMUX.HEVC-GRP.mkv")],
        &[],
    )
    .await;
    // Grabbed for season 1, bringing season 2's episodes 2 and 3 home too.
    sqlx::query(
        "UPDATE tmdb_episodes SET air_date = '2020-01-01';
         INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, seasons)
         VALUES ('a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S01-S02.1080p.BluRay',
             1, 1, '{}', 'downloading', 0, 0, '{\"2\": [2, 3]}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(part_for_season_two(&pool).await, Ok((4..=23).collect()));
    let season_two = crate::progress::seasons(&pool, 1)
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.season == 2)
        .unwrap();
    assert_eq!(season_two.step, crate::progress::Step::Downloading);
}

#[test]
fn a_seasons_own_pack_comes_before_one_of_several_as_good() {
    let decision = |rank: i64| serde_json::json!({ "rank": rank }).to_string();
    let mut releases = vec![
        (1, "Show.S01-S11.1080p.BluRay".to_owned(), decision(5)),
        (2, "Show.S01-S07.1080p.BluRay".to_owned(), decision(5)),
        (3, "Show.S02.1080p.BluRay".to_owned(), decision(5)),
        (4, "Show.S02.720p.WEB".to_owned(), decision(3)),
        (5, "Show.S02.2160p.BluRay".to_owned(), decision(9)),
    ];
    super::super::grabbing::fewer_seasons_first(&mut releases);
    let order: Vec<i64> = releases.iter().map(|(id, ..)| *id).collect();
    assert_eq!(order, [5, 3, 2, 1, 4], "quality first, then fewer seasons");
}

#[tokio::test]
async fn a_pack_brought_home_for_one_season_is_opened_again_for_another_still_missing() {
    let pool = setup().await;
    let (_pipeline, _fake) = some_anime(&pool, &[], &[]).await;
    let pack = "Some.Anime.S01-S02.1080p.BluRay";
    // Brought home for season 2 before, and again with its data gone from the seedbox.
    sqlx::query(
        "UPDATE tmdb_episodes SET air_date = '2020-01-01';
         INSERT INTO downloads (id, infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, deluge_removed)
         VALUES (1, lower(hex(randomblob(20))), ?1, 1, 2, '{}', 'imported', 0, 0, NULL),
                (2, lower(hex(randomblob(20))), ?1, 1, 2, '{}', 'imported', 0, 0, 'with_data')",
    )
    .bind(pack)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(crate::transfer::reopen_packs(&pool).await.unwrap(), 1);
    let rows: Vec<(String, i64, Option<String>)> =
        sqlx::query_as("SELECT state, season, seasons FROM downloads ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            ("completed".into(), 1, Some("{}".into())),
            ("imported".into(), 2, None)
        ],
        "season 1 next, from the one still on the seedbox"
    );
    let episodes: String = sqlx::query_scalar("SELECT episodes FROM downloads WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        !serde_json::from_str::<Vec<i64>>(&episodes)
            .unwrap()
            .is_empty()
    );
    // Looked at once: not again, once it's in.
    sqlx::query("UPDATE downloads SET state = 'imported' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(crate::transfer::reopen_packs(&pool).await.unwrap(), 0);
}

/// Every episode of Some Anime's three seasons on disk, named with `quality`.
fn every_episode(quality: &str) -> Vec<(i64, i64, String)> {
    [(1, 24), (2, 23), (3, 12)]
        .into_iter()
        .flat_map(|(season, count)| {
            (1..=count).map(move |e| {
                (
                    season,
                    e,
                    format!("Some.Anime.S{season:02}E{e:02}.{quality}.mkv"),
                )
            })
        })
        .collect()
}

/// Some Anime with `files` on disk and `pack` listed, searched for season 1: the pack's title
/// and decision as the search judged them.
async fn searched_pack(
    pool: &SqlitePool,
    files: &[(i64, i64, String)],
    pack: &str,
) -> (String, serde_json::Value) {
    let files: Vec<(i64, i64, &str)> = files.iter().map(|(s, e, n)| (*s, *e, n.as_str())).collect();
    let (_pipeline, _fake) = some_anime(pool, &files, &[pack]).await;
    sqlx::query("UPDATE tmdb_episodes SET air_date = '2020-01-01'")
        .execute(pool)
        .await
        .unwrap();
    let client = torznab::Client::new().unwrap();
    let search_id = search::search(pool, &client, None, season_one())
        .await
        .unwrap()
        .unwrap();
    let (title, decision, accepted): (String, String, bool) = sqlx::query_as(
        "SELECT title, decision, accepted FROM release_decisions WHERE search_id = ? AND title = ?",
    )
    .bind(search_id)
    .bind(pack)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(accepted, "{decision}");
    (title, serde_json::from_str(&decision).unwrap())
}

fn season_one() -> Target {
    Target::Series {
        id: 1,
        season: 1,
        episode: None,
    }
}

#[tokio::test]
async fn a_pack_of_better_copies_is_taken_for_every_season_it_holds_with_nothing_missing() {
    let pool = setup().await;
    let pack = "Some.Anime.S01-S03.2160p.BluRay.REMUX.HEVC-GRP";
    let (title, decision) = searched_pack(&pool, &every_episode("480p.WEB.x264-GRP"), pack).await;
    let wanted = search::load_wanted(&pool, season_one())
        .await
        .unwrap()
        .unwrap();
    let Ok(Kind::Part(part)) = grab_kind(&pool, season_one(), &wanted, &title, &decision)
        .await
        .unwrap()
    else {
        panic!("not taken in part");
    };
    assert_eq!(part.episodes, (1..=24).collect::<Vec<i64>>());
    assert_eq!(
        part.others,
        [(2, (1..=23).collect::<Vec<i64>>()), (3, (1..=12).collect())]
    );
    // Each file it replaces, every season's, waits for the whole pack and its successor.
    assert_eq!(part.replaces.len(), 59);
    assert!(
        part.replaces
            .iter()
            .any(|r| r.season == Some(3) && r.episode == Some(12))
    );
    assert!(
        part.said()
            .contains("season 3's episodes 1–12 too (12 replacing the file on disk)"),
        "{}",
        part.said()
    );
}

#[tokio::test]
async fn replacing_the_whole_series_takes_every_episode_whatever_the_profile_says() {
    let pool = setup().await;
    let pack = "Some.Anime.Complete.Series.1080p.BluRay.x264-GRP";
    let mut files = every_episode("2160p.BluRay.REMUX.HEVC-GRP");
    // One file holding two episodes stays, and so do its episodes.
    files.retain(|(s, e, _)| !(*s == 2 && (*e == 4 || *e == 5)));
    files.push((
        2,
        4,
        "Some.Anime.S02E04E05.2160p.BluRay.REMUX.HEVC-GRP.mkv".into(),
    ));
    let (title, decision) = searched_pack(&pool, &files, pack).await;
    sqlx::query("UPDATE media_files SET episode_end = 5 WHERE rel_path LIKE '%S02E04E05%'")
        .execute(&pool)
        .await
        .unwrap();
    let wanted = search::load_wanted(&pool, season_one())
        .await
        .unwrap()
        .unwrap();
    // Not better than the remuxes: a sync or search takes nothing of it.
    let kind = grab_kind(&pool, season_one(), &wanted, &title, &decision)
        .await
        .unwrap();
    assert!(kind.is_err(), "{kind:?}");
    let mut release = crate::release::parse(&title);
    release.episodes = crate::release::Episodes::Seasons(vec![1, 2, 3]);
    let part = crate::rss::whole_series(&pool, 1, 1, &[1, 2, 3], &wanted, &release, &decision)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(part.episodes, (1..=24).collect::<Vec<i64>>());
    let season_two: Vec<i64> = (1..=23).filter(|e| ![4, 5].contains(e)).collect();
    assert_eq!(part.others, [(2, season_two), (3, (1..=12).collect())]);
    assert_eq!(part.replaces.len(), 24 + 21 + 12);
    assert!(
        !part
            .replaces
            .iter()
            .any(|r| r.rel_path.contains("S02E04E05"))
    );
}
