use super::*;
use crate::db;
use crate::tmdb::testing::{FakeTmdb, Reply};

fn wanted(titles: &[&str], year: Option<i64>) -> Wanted {
    Wanted {
        titles: titles.iter().map(|t| (*t).to_owned()).collect(),
        year,
        tmdb_id: Some(7),
        ..Wanted::default()
    }
}

fn episode(season: i64, episode: i64) -> Target {
    Target::Series {
        id: 1,
        season,
        episode: Some(episode),
    }
}

fn check(wanted: &Wanted, target: Target, name: &str) -> Option<String> {
    mismatch(&release::parse(name), wanted, target)
}

#[test]
fn a_release_giving_several_of_a_titles_names_is_that_title() {
    let show = wanted(&["Blue Box", "アオのハコ"], None);
    for name in [
        "アオのハコ | Blue Box - S01E05 [1080p][WEB-DL]",
        "The Blue Box | アオのハコ - S01E05 [1080p][WEB-DL]",
        "[Group] アオのハコ | Blue Box - S01E05 (1080p)",
    ] {
        assert_eq!(check(&show, episode(1, 5), name), None, "{name}");
    }
    let film = wanted(&["The Hunt", "Jagten"], Some(2012));
    let movie = Target::Movie(1);
    for name in [
        "Jagten | The Hunt 2012 1080p BluRay x264-GRP",
        "Jagten (2012) | The Hunt (2012) 1080p BluRay x264-GRP",
    ] {
        assert_eq!(check(&film, movie, name), None, "{name}");
    }
    // The year and the episode are checked as ever.
    assert_eq!(
        check(&film, movie, "Jagten | The Hunt 2020 1080p BluRay x264-GRP").as_deref(),
        Some("it's from 2020, not 2012")
    );
    assert_eq!(
        check(
            &show,
            episode(1, 6),
            "アオのハコ | Blue Box - S01E05 [1080p]"
        )
        .as_deref(),
        Some("it isn't S01E06")
    );
}

#[test]
fn one_unknown_name_refuses_it() {
    let film = |title: &str, year, name: &str| {
        check(&wanted(&[title], Some(year)), Target::Movie(1), name).unwrap()
    };
    let show =
        |title: &str, name: &str| check(&wanted(&[title], None), episode(1, 5), name).unwrap();
    for why in [
        // Two films on one disc, and a programme's episode called like a film.
        film(
            "Death Proof",
            2007,
            "Planet Terror | Death Proof 2007 1080p BluRay x264-GRP",
        ),
        film(
            "The Choice",
            2016,
            "Frontline | The Choice 2016 1080p WEB h264-GRP",
        ),
        film("Rocky", 1976, "Rocky | Rocky II 1976 1080p BluRay x264-GRP"),
        // Later seasons, under their own names or numbers, and a spin-off.
        show(
            "Overlord",
            "Overlord III | Overlord S01E05 1080p WEB H264-GRP",
        ),
        show(
            "Attack on Titan",
            "Shingeki no Kyojin Season 3 Part 1 | Attack on Titan S01E05 1080p",
        ),
        show(
            "Demon Slayer",
            "Kimetsu no Yaiba Yuukaku-hen | Demon Slayer S01E05 1080p",
        ),
        show(
            "The Walking Dead",
            "The Walking Dead | Dead City S01E05 1080p WEB H264-GRP",
        ),
    ] {
        assert!(
            why.ends_with("not all of those are known names of the title"),
            "{why}"
        );
    }
}

#[test]
fn a_name_is_compared_whole_and_only_split_at_a_bar_between_spaces() {
    let show = wanted(&["Blue Box", "Ao no Hako"], None);
    for name in [
        "Red Box | Green Box - S01E05 [1080p]",
        "Blue Box Stories | Ao no Hako Stories - S01E05 [1080p]",
        "Ao no Hako|Blue Box - S01E05 [1080p]",
        "Ao no Hako / Blue Box - S01E05 [1080p]",
    ] {
        let why = check(&show, episode(1, 5), name).unwrap();
        assert!(why.ends_with("not \"Blue Box\""), "{name}: {why}");
    }
    // A title that has a bar itself is found by the whole of it.
    let barred = wanted(&["Left | Right"], None);
    assert_eq!(
        check(&barred, episode(1, 5), "Left | Right - S01E05 [1080p]"),
        None
    );
    assert!(check(&barred, episode(1, 5), "Left - S01E05 [1080p]").is_some());
}

#[test]
fn seasons_and_arcs_names_arent_the_whole_titles() {
    let kept = |own: &[&str], listed: &[&str]| {
        let owned = |list: &[&str]| list.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        whole_title_only(&owned(own), owned(listed))
    };
    assert_eq!(
        kept(
            &["Demon Slayer: Kimetsu no Yaiba", "鬼滅の刃"],
            &[
                "Kimetsu no Yaiba: Yuukaku-hen",
                "Demon Slayer: Kimetsu no Yaiba Entertainment District Arc",
                "Kimetsu no Yaiba",
                "Blade of Demon Destruction",
                "Demon Slayer Season 2",
                "鬼滅の刃 遊郭編",
                "",
            ]
        ),
        ["Kimetsu no Yaiba", "Blade of Demon Destruction"]
    );
    assert_eq!(
        kept(
            &["Overlord"],
            &[
                "Ōbārōdo",
                "オーバーロード",
                "オーバーロードⅢ",
                "Overlord III",
                "Ōbārōdo 2",
                "Over Lord II"
            ]
        ),
        ["Ōbārōdo", "オーバーロード"]
    );
    assert_eq!(
        kept(
            &["Natsume's Book of Friends"],
            &["Natsume Yuujinchou", "Zoku Natsume Yuujinchou"]
        ),
        ["Natsume Yuujinchou"]
    );
    // With no plain name beside it, a number or a word for a part still tells.
    assert!(
        kept(
            &["Attack on Titan"],
            &["Shingeki no Kyojin: The Final Season"]
        )
        .is_empty()
    );
    assert!(
        kept(
            &["Overlord"],
            &["Ōbārōdo III", "Ōbārōdo S3", "オーバーロードⅢ"]
        )
        .is_empty()
    );
    assert_eq!(
        kept(
            &["Mob Psycho 100"],
            &["Mobu Saiko 100", "Mobu Saiko 100 II", "モブサイコ100"]
        ),
        ["Mobu Saiko 100", "モブサイコ100"]
    );
}

#[tokio::test]
async fn tmdb_says_what_a_title_is_also_called() {
    let pool = db::open_in_memory().await;
    let fake = FakeTmdb::default();
    fake.reply(
        "/tv/7/alternative_titles",
        vec![Reply::ok(serde_json::json!({ "id": 7, "results": [
            { "iso_3166_1": "JP", "title": "Ao no Hako", "type": "romaji" },
            { "iso_3166_1": "JP", "title": "Ao no Hako Season 2", "type": "" } ] }))],
    )
    .reply(
        "/movie/7/alternative_titles",
        vec![Reply::ok(serde_json::json!({ "id": 7, "titles": [
            { "iso_3166_1": "DK", "title": "Jagten", "type": "" } ] }))],
    );
    sqlx::query("INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (7, 'Blue Box', 0)")
        .execute(&pool)
        .await
        .unwrap();
    let season = async |season: i64| {
        sqlx::query(
            "INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
             VALUES (7, ?1, 1, 70 + ?1)",
        )
        .bind(season)
        .execute(&pool)
        .await
        .unwrap();
    };
    season(0).await;
    season(1).await;
    let tmdb = fake.start().await;
    let ask = async |wanted: &Wanted, target, name: &str, looked: &mut Looked| {
        also_called(
            &pool,
            Some(&tmdb),
            wanted,
            target,
            &release::parse(name),
            looked,
        )
        .await
        .unwrap()
    };
    let show = wanted(&["Blue Box"], None);
    let mut looked = Looked::default();
    let name = "Ao no Hako | Blue Box - S01E05 [1080p]";
    assert!(check(&show, episode(1, 5), name).is_some());
    let known = ask(&show, episode(1, 5), name, &mut looked).await.unwrap();
    assert_eq!(known.titles, ["Blue Box", "Ao no Hako"]);
    assert_eq!(check(&known, episode(1, 5), name), None);
    let second = "Ao no Hako Season 2 | Blue Box - S01E05 [1080p]";
    let known = ask(&show, episode(1, 5), second, &mut looked)
        .await
        .unwrap();
    assert!(check(&known, episode(1, 5), second).is_some());
    assert_eq!(fake.log.lock().unwrap().len(), 1, "asked once a search");

    let film = wanted(&["The Hunt"], Some(2012));
    let name = "Jagten | The Hunt 2012 1080p BluRay x264-GRP";
    let known = ask(&film, Target::Movie(1), name, &mut Looked::default()).await;
    assert_eq!(check(&known.unwrap(), Target::Movie(1), name), None);

    // Nothing in question, nothing asked: one name, or none that's the title's.
    let asked = fake.log.lock().unwrap().len();
    for name in [
        "Blue Box - S01E05 [1080p]",
        "Red Box | Green Box - S01E05 [1080p]",
    ] {
        let known = ask(&show, episode(1, 5), name, &mut Looked::default()).await;
        assert!(known.is_none(), "{name}");
    }
    assert_eq!(fake.log.lock().unwrap().len(), asked);
    // TMDB not knowing the title leaves it refused.
    let lost = Wanted {
        tmdb_id: Some(8),
        ..show.clone()
    };
    let name = "Ao no Hako | Blue Box - S01E05 [1080p]";
    let known = ask(&lost, episode(1, 5), name, &mut Looked::default()).await;
    assert!(known.is_none());

    // With a second season, one of the names could be that season's own, counted from 1 again:
    // only a release that says it's a later season is taken.
    season(2).await;
    for name in [
        "Ao no Hako | Blue Box - S01E05 [1080p]",
        "[Group] Ao no Hako | Blue Box - 05 (1080p)",
        "Ao no Hako | Blue Box S01 1080p WEB H264-GRP",
        "Ao no Hako | Blue Box Complete Series 1080p WEB H264-GRP",
    ] {
        let known = ask(&show, episode(1, 5), name, &mut Looked::default()).await;
        assert!(known.is_none(), "{name}");
    }
    let name = "Ao no Hako | Blue Box - S02E05 [1080p]";
    let known = ask(&show, episode(2, 5), name, &mut Looked::default()).await;
    assert_eq!(check(&known.unwrap(), episode(2, 5), name), None);
}
