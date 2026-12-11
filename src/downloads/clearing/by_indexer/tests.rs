use serde_json::{Value, json};

use super::*;
use crate::config::Secret;
use crate::db;
use crate::deluge::testing;

const PUBLIC: &str = "a11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const PRIVATE: &str = "b11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const UNSET: &str = "c11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const COPYING: &str = "d11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const THEIRS: &str = "e11bae70b2fdd9eb95b63e746f8594dce2650b0c";

/// Indexers 1 public, 2 private (ratio 1 or 10 hours), 3 not set; downloads, all from Melete
/// and imported but 4: 1 from the public one, 2 from the private one, 3 from the one not set,
/// 4 from the public one still being copied home, 5 from the public one but in Deluge before
/// Melete grabbed it. Deluge has every one, seeding at a ratio of 0.5 for an hour.
async fn rig() -> (SqlitePool, deluge::Client, testing::Shared) {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at, tracker, seed_ratio, seed_hours)
         VALUES (1, 'Open', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'public', NULL, NULL),
                (2, 'Closed', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'private', 1.0, 10.0),
                (3, 'Unset', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, NULL, NULL, NULL)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, decision, state, added_here, indexer_id,
                 added_at, updated_at)
         VALUES (1, ?1, 'A', '{}', 'imported', 1, 1, 0, 0),
                (2, ?2, 'B', '{}', 'imported', 1, 2, 0, 0),
                (3, ?3, 'C', '{}', 'imported', 1, 3, 0, 0),
                (4, ?4, 'D', '{}', 'transferring', 1, 1, 0, 0),
                (5, ?5, 'E', '{}', 'imported', 0, 1, 0, 0)",
    )
    .bind(PUBLIC)
    .bind(PRIVATE)
    .bind(UNSET)
    .bind(COPYING)
    .bind(THEIRS)
    .execute(&pool)
    .await
    .unwrap();
    let (url, fake) = testing::start().await;
    for hash in [PUBLIC, PRIVATE, UNSET, COPYING, THEIRS] {
        fake.lock()
            .unwrap()
            .torrents
            .insert(hash.into(), seeding(0.5, 3600));
    }
    let client = deluge::Client::new(&url, Secret::for_tests("pw")).unwrap();
    (pool, client, fake)
}

fn seeding(ratio: f64, seeding_time: i64) -> Value {
    let mut status = testing::status("A", "Seeding", 100.0, true);
    status["ratio"] = json!(ratio);
    status["seeding_time"] = json!(seeding_time);
    status
}

async fn set(pool: &SqlitePool, name: &str, value: &str) {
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

async fn removed(pool: &SqlitePool) -> Vec<(i64, Option<String>)> {
    sqlx::query_as("SELECT id, deluge_removed FROM downloads ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_public_trackers_torrent_goes_once_imported_and_a_private_ones_once_seeded() {
    let (pool, deluge, fake) = rig().await;
    // The general setting says never: it no longer decides for indexers that are set.
    assert_eq!(clear_by_indexer(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(
        removed(&pool).await,
        [
            (1, Some("kept_data".into())),
            (2, None),
            (3, None),
            (4, None),
            (5, None)
        ]
    );
    assert!(fake.lock().unwrap().data_removed.is_empty(), "data kept");
    // The private one reaches its ratio.
    fake.lock()
        .unwrap()
        .torrents
        .insert(PRIVATE.into(), seeding(1.0, 3600));
    assert_eq!(clear_by_indexer(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(removed(&pool).await[1], (2, Some("kept_data".into())));
    // The one from an indexer not set is left to the general setting, and so are the one being
    // copied home and the one Melete didn't add.
    let left: Vec<String> = fake.lock().unwrap().torrents.keys().cloned().collect();
    assert_eq!(left.len(), 3);
    assert!(
        ![PUBLIC, PRIVATE]
            .iter()
            .any(|h| left.contains(&h.to_string()))
    );
}

#[tokio::test]
async fn a_private_trackers_torrent_also_goes_after_its_hours() {
    let (pool, deluge, fake) = rig().await;
    fake.lock()
        .unwrap()
        .torrents
        .insert(PRIVATE.into(), seeding(0.1, 10 * 3600));
    assert_eq!(clear_by_indexer(&pool, &deluge).await.unwrap(), 2);
    assert_eq!(removed(&pool).await[1], (2, Some("kept_data".into())));
}

#[tokio::test]
async fn the_general_setting_still_says_whether_the_data_goes() {
    let (pool, deluge, fake) = rig().await;
    set(&pool, REMOVE_SETTING, "with_data").await;
    assert_eq!(clear_by_indexer(&pool, &deluge).await.unwrap(), 1);
    assert_eq!(fake.lock().unwrap().data_removed, [PUBLIC]);
    assert_eq!(removed(&pool).await[0], (1, Some("with_data".into())));
}

#[tokio::test]
async fn the_general_setting_leaves_indexers_that_are_set_alone() {
    let (pool, deluge, fake) = rig().await;
    // Remove after import with no wait: only the one from the indexer not set goes; the
    // private one waits for its ratio.
    set(&pool, REMOVE_SETTING, "kept_data").await;
    let clearing = Clearing::from_settings(&pool).await.unwrap().unwrap();
    assert_eq!(clear_imported(&pool, &deluge, &clearing).await.unwrap(), 1);
    assert_eq!(
        removed(&pool).await,
        [
            (1, None),
            (2, None),
            (3, Some("kept_data".into())),
            (4, None),
            (5, None)
        ]
    );
    assert!(fake.lock().unwrap().torrents.contains_key(PRIVATE));
}

#[tokio::test]
async fn an_indexer_removed_hands_its_torrents_back_to_the_general_setting() {
    let (pool, deluge, _fake) = rig().await;
    sqlx::query("DELETE FROM indexers WHERE id = 2")
        .execute(&pool)
        .await
        .unwrap();
    set(&pool, REMOVE_SETTING, "kept_data").await;
    let clearing = Clearing::from_settings(&pool).await.unwrap().unwrap();
    assert_eq!(clear_imported(&pool, &deluge, &clearing).await.unwrap(), 2);
    let ids: Vec<i64> = removed(&pool)
        .await
        .into_iter()
        .filter_map(|(id, how)| how.map(|_| id))
        .collect();
    assert_eq!(ids, [2, 3]);
}
