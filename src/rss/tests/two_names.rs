use super::*;
use crate::tmdb::testing::{FakeTmdb, Reply};

/// Two wanted series, "Blue Box" and "Red Box", each with season 1 monitored and its twelve
/// episodes listed.
async fn want_boxes(pool: &SqlitePool) {
    for (id, title) in [(1, "Blue Box"), (2, "Red Box")] {
        sqlx::query(
            "INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (?1, ?2, 0);
             INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id)
             WITH RECURSIVE n(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM n WHERE value < 12)
             SELECT ?1, 1, value, ?1 * 100 + value FROM n;
             INSERT INTO wanted_series (id, tmdb_id, tvdb_id, title, year, monitored, series_type,
                 quality_profile, source, added_at, original_language)
             VALUES (?1, ?1, ?1, ?2, 2024, 1, 'anime', '4K Preferred', 'sonarr', 0, 'en');
             INSERT INTO wanted_seasons (wanted_series_id, season, monitored) VALUES (?1, 1, 1)",
        )
        .bind(id)
        .bind(title)
        .execute(pool)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn a_release_giving_two_names_is_taken_only_when_both_are_the_titles() {
    let pool = setup().await;
    want_boxes(&pool).await;
    let feed = indexer(&pool, "[5000]").await;
    feed.lock().unwrap().0 = releases(&[
        ("Ao no Hako | Blue Box - S01E05 1080p WEB H264-GRP", ""),
        // Its number counts from the first episode, since both names are the show's own.
        (
            "[SubsPlease] Ao no Hako | Blue Box - 07 (1080p) [ABCD1234].mkv",
            "",
        ),
        ("Kon no Hako | Blue Box - S01E08 1080p WEB H264-GRP", ""),
        ("Red Box | Blue Box - S01E06 1080p WEB H264-GRP", ""),
        ("Red Boxes | Blue Boxes - S01E06 1080p WEB H264-GRP", ""),
    ]);
    let fake = FakeTmdb::default();
    fake.reply(
        "/tv/1/alternative_titles",
        vec![Reply::ok(serde_json::json!({ "id": 1, "results": [
            { "iso_3166_1": "JP", "title": "Ao no Hako", "type": "" } ] }))],
    );
    let tmdb = fake.start().await;
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, Some(&tmdb), None)
        .await
        .unwrap()
        .unwrap();
    let verdicts = verdicts(&pool, &view).await;
    let of = |part: &str| -> Vec<(bool, Option<String>)> {
        verdicts
            .iter()
            .filter(|(title, ..)| title.contains(part))
            .map(|(_, accepted, why)| (*accepted, why.clone()))
            .collect()
    };
    assert_eq!(of("S01E05"), [(true, None)]);
    assert_eq!(of("Blue Box - 07"), [(true, None)]);
    let unknown =
        "it's \"Kon no Hako | Blue Box\", and not all of those are known names of the title";
    assert_eq!(of("S01E08"), [(false, Some(unknown.to_owned()))]);
    let either = Some("it could be any of 2 wanted titles named \"Red Box | Blue Box\"".to_owned());
    assert_eq!(of("S01E06"), [(false, either.clone()), (false, either)]);
    assert_eq!(verdicts.len(), 5, "{verdicts:?}");
}
