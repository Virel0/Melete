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
        "In Deluge, 2 torrents carry Melete's label that it no longer follows, and 1 other \
         torrent is in error. Melete leaves them be: remove them in Deluge if they aren't needed."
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
