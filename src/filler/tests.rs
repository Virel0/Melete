use super::*;

const SOME_INDEX: &str = r#"{
  "name": "FillerLists anime filler data",
  "url": "https://example.com/data",
  "licence": { "name": "CC BY-SA 4.0", "url": "https://creativecommons.org/licenses/by-sa/4.0/" },
  "credit": "Anime filler data from FillerLists and its sources, under CC BY-SA 4.0.",
  "updated": "2026-11-30",
  "shows": [
    { "show": "some-anime", "ids": { "tmdb": 100 } },
    { "show": "no-tmdb", "ids": { "tvdb": 7 } }
  ]
}"#;

/// Some Anime's five episodes, weekly from 2020-01-05, in another column order than
/// FillerLists' with a quoted title holding a comma; and a show without a TMDB id.
const SOME_EPISODES: &str = "n,show,title,airdate,type\r
1,some-anime,\"Start, again\",2020-01-05,canon\r
2,some-anime,Beach day,2020-01-12,filler\r
3,some-anime,Half and half,2020-01-19,mixed\r
4,some-anime,Who knows,2020-01-26,unknown\r
5,some-anime,Hot springs,2020-02-02,filler\r
1,no-tmdb,Elsewhere,2020-01-01,filler\r
";

/// Some Anime on TMDB: a special, then season 1 of two episodes and season 2 of three, TMDB
/// ids 1001 to 1005 in order; episode 5's air date is a week off FillerLists'.
async fn pool() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO tmdb_series (tmdb_id, tvdb_id, name, fetched_at) VALUES (100, 200, 'Some Anime', 10);
         INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, air_date) VALUES
             (100, 0, 1, 1900, '2020-01-01'),
             (100, 1, 1, 1001, '2020-01-05'),
             (100, 1, 2, 1002, '2020-01-13'),
             (100, 2, 1, 1003, NULL),
             (100, 2, 2, 1004, '2020-01-26'),
             (100, 2, 3, 1005, '2020-02-09');",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

#[test]
fn the_shipped_data_reads_and_every_show_with_a_tmdb_id_has_episodes() {
    let data = read(SHOWS, EPISODES).unwrap();
    let index: serde_json::Value = serde_json::from_str(SHOWS).unwrap();
    let with_tmdb: Vec<i64> = index["shows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["ids"]["tmdb"].as_i64())
        .collect();
    assert!(!with_tmdb.is_empty());
    for id in with_tmdb {
        let listed = &data.shows[&id];
        assert!(
            listed.iter().any(|l| l.mark.is_some()),
            "show {id} has no marks"
        );
    }
    assert!(!data.index.credit.is_empty() && !data.index.licence.url.is_empty());
}

#[tokio::test]
async fn marks_follow_tmdbs_order_counted_through_its_seasons_and_need_the_dates_to_agree() {
    let data = read(SOME_INDEX, SOME_EPISODES).unwrap();
    let pool = pool().await;
    let marks = marks_in(&data, &pool, 100).await.unwrap();
    // The special isn't counted; a day off is the same episode, and no date can't show it is;
    // "unknown" has no mark, and episode 5, a week off, is some other episode.
    let want = HashMap::from([(1001, Mark::Canon), (1002, Mark::Filler)]);
    assert_eq!(marks, want);
    assert!(
        marks_in(&data, &pool, 999).await.unwrap().is_empty(),
        "a series it doesn't have"
    );
}

#[test]
fn the_source_names_the_credit_and_licence_for_a_series_it_has() {
    let data = read(SOME_INDEX, SOME_EPISODES).unwrap();
    let source = source_in(&data, Some(100));
    assert_eq!(source["name"], "FillerLists");
    assert_eq!(
        source["credit"],
        "Anime filler data from FillerLists and its sources, under CC BY-SA 4.0."
    );
    assert_eq!(source["licence"]["name"], "CC BY-SA 4.0");
    assert_eq!(source["url"], "https://example.com/data");
    assert_eq!(source["updated"], "2026-11-30");
    assert_eq!(source_in(&data, Some(999)), Value::Null);
    assert_eq!(source_in(&data, None), Value::Null);
}

#[test]
fn data_not_as_expected_is_refused() {
    let no_type = "show,n,airdate\nsome-anime,1,2020-01-05\n";
    assert_eq!(
        read(SOME_INDEX, no_type).err().unwrap(),
        "all.csv has no type column"
    );
    let new_label = "show,n,airdate,type\nsome-anime,1,2020-01-05,recap\n";
    assert_eq!(
        read(SOME_INDEX, new_label).err().unwrap(),
        "an episode is labelled \"recap\""
    );
    let no_number = "show,n,airdate,type\nsome-anime,0,2020-01-05,canon\n";
    assert!(read(SOME_INDEX, no_number).is_err());
    assert!(read("{}", SOME_EPISODES).is_err());
    let twice =
        "show,n,airdate,type\nsome-anime,1,2020-01-05,canon\nsome-anime,1,2020-01-05,filler\n";
    assert_eq!(
        read(SOME_INDEX, twice).err().unwrap(),
        "some-anime: episode 1 twice"
    );
    let one_id = SOME_INDEX.replace(r#""tvdb": 7"#, r#""tmdb": 100"#);
    assert_eq!(
        read(&one_id, SOME_EPISODES).err().unwrap(),
        "shows.json gives two shows one TMDB id"
    );
    assert_eq!(read(SOME_INDEX, "").err().unwrap(), "all.csv is empty");
}

#[test]
fn days_are_counted_from_1970() {
    assert_eq!(day("1970-01-01"), Some(0));
    for unix_day in [-1, 59, 365, 11_016, 20_000, 20_422] {
        assert_eq!(day(&crate::follow::date(unix_day * 86_400)), Some(unix_day));
    }
    for bad in ["", "2020", "2020-13-01", "2020-01-xx", "2020-00-10"] {
        assert_eq!(day(bad), None, "{bad}");
    }
}
