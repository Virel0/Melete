use serde_json::json;

use super::*;
use crate::config::Secret;
use crate::db;
use crate::deluge::{LABEL, testing};

/// Followed by Melete, with its label.
const FOLLOWED: &str = "a11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// With Melete's label, added two hours ago, and no download of Melete's.
const LEFT: &str = "b11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// With Melete's label, added ten minutes ago: a grab may not have recorded it yet.
const JUST_ADDED: &str = "c11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// With Melete's label, whose download Melete counts as removed from Deluge.
const REMOVED: &str = "d11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// Someone else's, seeding, with no label.
const THEIRS: &str = "e11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// With Melete's label, but Deluge doesn't say when it was added.
const UNDATED: &str = "f11bae70b2fdd9eb95b63e746f8594dce2650b0c";

async fn rig() -> (SqlitePool, deluge::Client, testing::Shared) {
    rig_with(true).await
}

/// Two downloads of Melete's, the torrents above in Deluge, and Melete's label set up there
/// when `set_up`.
async fn rig_with(set_up: bool) -> (SqlitePool, deluge::Client, testing::Shared) {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, decision, state, added_here, labelled,
                 deluge_removed, added_at, updated_at)
         VALUES (1, ?1, 'A', '{}', 'downloading', 1, 'set', NULL, 0, 0),
                (2, ?2, 'D', '{}', 'imported', 1, 'set', 'kept_data', 0, 0)",
    )
    .bind(FOLLOWED)
    .bind(REMOVED)
    .execute(&pool)
    .await
    .unwrap();
    let (url, fake) = testing::start().await;
    let now = unix_now() as f64;
    for (hash, label, added) in [
        (FOLLOWED, LABEL, Some(now - 7200.0)),
        (LEFT, LABEL, Some(now - 7200.0)),
        (JUST_ADDED, LABEL, Some(now - 600.0)),
        (REMOVED, LABEL, Some(now - 7200.0)),
        (THEIRS, "", Some(now - 7200.0)),
        (UNDATED, LABEL, None),
    ] {
        let mut status = testing::status("A", "Seeding", 100.0, true);
        status["label"] = json!(label);
        if let Some(added) = added {
            status["time_added"] = json!(added);
        }
        fake.lock().unwrap().torrents.insert(hash.into(), status);
    }
    let deluge = deluge::Client::new(&url, Secret::for_tests("pw")).unwrap();
    if set_up {
        deluge.set_up_label(None).await.unwrap();
    }
    (pool, deluge, fake)
}

async fn listed(pool: &SqlitePool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT infohash, kind FROM download_leftovers ORDER BY infohash")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn in_error(fake: &testing::Shared, hash: &str) {
    fake.lock().unwrap().torrents.get_mut(hash).unwrap()["state"] = json!("Error");
}

#[tokio::test]
async fn torrents_with_the_label_that_melete_no_longer_follows_are_listed_and_left_be() {
    let (pool, deluge, fake) = rig().await;
    assert_eq!(find_leftovers(&pool, &deluge).await.unwrap(), 2);
    assert_eq!(
        listed(&pool).await,
        [
            (LEFT.into(), "labelled".into()),
            (REMOVED.into(), "labelled".into())
        ]
    );
    let fake = fake.lock().unwrap();
    assert_eq!(fake.torrents.len(), 6, "every torrent stays in Deluge");
    assert!(!fake.calls.iter().any(|c| c == "core.remove_torrent"));
}

#[tokio::test]
async fn torrents_in_error_are_listed_unless_melete_follows_them() {
    let (pool, deluge, fake) = rig().await;
    for hash in [FOLLOWED, LEFT, THEIRS] {
        in_error(&fake, hash);
    }
    assert_eq!(find_leftovers(&pool, &deluge).await.unwrap(), 3);
    assert_eq!(
        listed(&pool).await,
        [
            (LEFT.into(), "labelled".into()),
            (REMOVED.into(), "labelled".into()),
            (THEIRS.into(), "errored".into()),
        ],
        "one Melete follows shows as its download's failure instead"
    );
    let finding = leftovers_finding(&pool).await.unwrap().unwrap();
    assert_eq!(finding.code, "download_server_leftovers");
    assert_eq!(finding.level, Level::Waiting);
    assert_eq!(finding.count, 3);
    assert_eq!(
        finding.message,
        "In Deluge, 2 torrents carry Melete's label that it no longer follows: each goes, with \
         its data, once it has seeded as its indexer asks, or as a private tracker might when \
         Melete doesn't know which. 1 other torrent is in error: Melete leaves it be; remove it \
         in Deluge if it isn't needed."
    );
    assert!(fake.lock().unwrap().torrents.contains_key(THEIRS));
}

#[tokio::test]
async fn the_label_is_asked_about_only_once_it_is_set_up() {
    let (pool, deluge, _) = rig_with(false).await;
    assert_eq!(find_leftovers(&pool, &deluge).await.unwrap(), 0);
    assert!(listed(&pool).await.is_empty());
    assert!(leftovers_finding(&pool).await.unwrap().is_none());
}

#[tokio::test]
async fn an_odd_answer_from_deluge_keeps_the_last_list() {
    let (pool, deluge, fake) = rig().await;
    find_leftovers(&pool, &deluge).await.unwrap();
    fake.lock().unwrap().ignores_filters = true;
    assert!(
        find_leftovers(&pool, &deluge).await.is_err(),
        "a torrent without the label isn't taken for Melete's"
    );
    assert_eq!(
        listed(&pool).await,
        [
            (LEFT.into(), "labelled".into()),
            (REMOVED.into(), "labelled".into())
        ]
    );
}

#[tokio::test]
async fn no_leftovers_no_finding() {
    let (pool, _, _) = rig().await;
    assert!(leftovers_finding(&pool).await.unwrap().is_none());
}

/// Lists the leftovers, then counts them as found two hours ago.
async fn found_long_ago(pool: &SqlitePool, deluge: &deluge::Client) {
    find_leftovers(pool, deluge).await.unwrap();
    sqlx::query("UPDATE download_leftovers SET listed_at = listed_at - 7200")
        .execute(pool)
        .await
        .unwrap();
}

/// Sets how long a torrent has seeded, in days, and its share ratio.
fn seeded(fake: &testing::Shared, hash: &str, days: i64, ratio: f64) {
    let mut fake = fake.lock().unwrap();
    let status = fake.torrents.get_mut(hash).unwrap();
    status["seeding_time"] = json!(days * 86_400);
    status["ratio"] = json!(ratio);
}

fn removed_with_data(fake: &testing::Shared) -> Vec<String> {
    let mut removed = fake.lock().unwrap().data_removed.clone();
    removed.sort();
    removed
}

#[tokio::test]
async fn a_leftover_with_the_label_goes_with_its_data_once_seeded_and_found_an_hour_ago() {
    let (pool, deluge, fake) = rig().await;
    for hash in [LEFT, JUST_ADDED, REMOVED, THEIRS, UNDATED, FOLLOWED] {
        seeded(&fake, hash, 15, 0.0);
    }
    in_error(&fake, THEIRS);
    // Found just now: nothing goes for an hour, whatever Deluge says of when it was added.
    find_leftovers(&pool, &deluge).await.unwrap();
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    assert!(removed_with_data(&fake).is_empty());

    found_long_ago(&pool, &deluge).await;
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 2);
    assert_eq!(removed_with_data(&fake), [LEFT, REMOVED]);
    let fake = fake.lock().unwrap();
    for hash in [FOLLOWED, JUST_ADDED, THEIRS, UNDATED] {
        assert!(fake.torrents.contains_key(hash), "{hash} stays");
    }
}

#[tokio::test]
async fn whose_indexer_is_unknown_seeds_to_a_ratio_of_one_or_two_weeks() {
    let (pool, deluge, fake) = rig().await;
    found_long_ago(&pool, &deluge).await;
    seeded(&fake, LEFT, 13, 0.9);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    // The general wait asks more: it's kept to.
    set_general(&pool, "2").await;
    seeded(&fake, LEFT, 13, 1.5);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    seeded(&fake, LEFT, 13, 2.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed_with_data(&fake), [LEFT]);

    // A general wait that isn't a number keeps them all.
    set_general(&pool, "soon").await;
    seeded(&fake, REMOVED, 30, 5.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
}

#[tokio::test]
async fn one_taken_off_the_list_seeds_as_its_indexer_asks() {
    let (pool, deluge, fake) = rig().await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at, tracker, seed_ratio)
         VALUES (1, 'Closed', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'private', 3.0),
                (2, 'Open', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'public', NULL);
         INSERT INTO downloads (id, infohash, title, decision, state, added_here, labelled,
                 indexer_id, added_at, updated_at)
         VALUES (5, ?1, 'L', '{}', 'downloading', 1, 'set', 1, 0, 0);
         DELETE FROM downloads WHERE id = 5;
         UPDATE downloads SET indexer_id = 2 WHERE id = 2",
    )
    .bind(LEFT)
    .execute(&pool)
    .await
    .unwrap();
    found_long_ago(&pool, &deluge).await;
    // A private tracker's, past two weeks but short of its ratio of 3: it stays. A public
    // tracker's goes at once.
    seeded(&fake, LEFT, 30, 2.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed_with_data(&fake), [REMOVED]);
    seeded(&fake, LEFT, 30, 3.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed_with_data(&fake), [LEFT, REMOVED]);
}

#[tokio::test]
async fn one_whose_indexer_has_no_type_seeds_as_chosen_for_trackers_of_unknown_type() {
    let (pool, deluge, fake) = rig().await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at)
         VALUES (1, 'Unset', 'u', '', 1, '[]', '[]', '[]', 'melete', 0);
         INSERT INTO downloads (id, infohash, title, decision, state, added_here, labelled,
                 indexer_id, added_at, updated_at)
         VALUES (5, ?1, 'L', '{}', 'downloading', 1, 'set', 1, 0, 0);
         DELETE FROM downloads WHERE id = 5",
    )
    .bind(LEFT)
    .execute(&pool)
    .await
    .unwrap();
    found_long_ago(&pool, &deluge).await;
    seeded(&fake, LEFT, 13, 0.5);
    seeded(&fake, REMOVED, 13, 0.5);
    // Waiting as for a private tracker: short of a ratio of 1 or two weeks, both stay.
    set_setting(&pool, crate::downloads::UNKNOWN_TRACKERS_SETTING, "private").await;
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    seeded(&fake, LEFT, 14, 0.5);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed_with_data(&fake), [LEFT]);

    // Following the general settings, the default: with no general wait, the one whose
    // indexer is known goes at once; the one whose indexer can't be known still waits.
    let (pool, deluge, fake) = rig().await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at)
         VALUES (1, 'Unset', 'u', '', 1, '[]', '[]', '[]', 'melete', 0);
         INSERT INTO downloads (id, infohash, title, decision, state, added_here, labelled,
                 indexer_id, added_at, updated_at)
         VALUES (5, ?1, 'L', '{}', 'downloading', 1, 'set', 1, 0, 0);
         DELETE FROM downloads WHERE id = 5",
    )
    .bind(LEFT)
    .execute(&pool)
    .await
    .unwrap();
    found_long_ago(&pool, &deluge).await;
    seeded(&fake, LEFT, 0, 0.0);
    seeded(&fake, REMOVED, 13, 0.5);
    set_setting(&pool, crate::downloads::UNKNOWN_TRACKERS_SETTING, "general").await;
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed_with_data(&fake), [LEFT]);
}

#[tokio::test]
async fn one_a_download_follows_again_by_then_stays() {
    let (pool, deluge, fake) = rig().await;
    found_long_ago(&pool, &deluge).await;
    seeded(&fake, LEFT, 30, 5.0);
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, decision, state, added_here, added_at, updated_at)
         VALUES (6, ?, 'L', '{}', 'downloading', 1, 0, 0)",
    )
    .bind(LEFT)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    // Nor one that has lost the label since it was found.
    fake.lock().unwrap().torrents.get_mut(REMOVED).unwrap()["label"] = json!("");
    seeded(&fake, REMOVED, 30, 5.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    assert!(removed_with_data(&fake).is_empty());
}

#[tokio::test]
async fn nothing_goes_until_the_label_is_set_up() {
    let (pool, deluge, fake) = rig_with(false).await;
    sqlx::query(
        "INSERT INTO download_leftovers (infohash, kind, listed_at) VALUES (?, 'labelled', 0)",
    )
    .bind(LEFT)
    .execute(&pool)
    .await
    .unwrap();
    seeded(&fake, LEFT, 30, 5.0);
    assert_eq!(clear_leftovers(&pool, &deluge).await.unwrap(), 0);
    assert!(removed_with_data(&fake).is_empty());
}

/// Sets the general share ratio to wait for.
async fn set_general(pool: &SqlitePool, ratio: &str) {
    set_setting(pool, crate::downloads::RATIO_SETTING, ratio).await;
}

/// Saves a setting.
async fn set_setting(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(name)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}
