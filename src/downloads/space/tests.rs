use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use serde_json::json;

use super::*;
use crate::config::Secret;
use crate::db;
use crate::deluge::testing;

const OLD: &str = "a11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const NEWER: &str = "b11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const THEIRS: &str = "c11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const COPYING: &str = "d11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const NEWEST: &str = "e11bae70b2fdd9eb95b63e746f8594dce2650b0c";

type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// Alerts go to a webhook on this machine; returns what it was sent: titles and messages.
async fn alerts_to(pool: &SqlitePool) -> Seen {
    let seen = Seen::default();
    let kept = seen.clone();
    let app = axum::Router::new().route(
        "/hook",
        post(move |headers: HeaderMap, body: String| async move {
            let title = headers["title"].to_str().unwrap().to_owned();
            kept.lock().unwrap().push((title, body));
            StatusCode::OK
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    set(pool, "MELETE_ALERT_WEBHOOK_URL", &at).await;
    seen
}

/// Saves a setting as the web UI does: emptied, it's taken away.
async fn set(pool: &SqlitePool, name: &str, value: &str) {
    if value.is_empty() {
        sqlx::query("DELETE FROM settings WHERE name = ?")
            .bind(name)
            .execute(pool)
            .await
            .unwrap();
        return;
    }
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

/// Downloads, all imported but 4: 1 the oldest Melete added, 2 a newer one, 3 one in Deluge
/// before Melete grabbed it, 4 added by Melete and still being copied home, 5 the newest Melete
/// added. Each is 3 GB, seeding at a ratio of 0.5 (5 at 2).
async fn rig() -> (SqlitePool, Pipeline, testing::Shared) {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, decision, state, added_here, completed_at,
                 added_at, updated_at)
         VALUES (1, ?1, 'A', '{}', 'imported', 1, 100, 0, 0),
                (2, ?2, 'B', '{}', 'imported', 1, 200, 0, 0),
                (3, ?3, 'C', '{}', 'imported', 0, 50, 0, 0),
                (4, ?4, 'D', '{}', 'transferring', 1, 60, 0, 0),
                (5, ?5, 'E', '{}', 'imported', 1, 300, 0, 0)",
    )
    .bind(OLD)
    .bind(NEWER)
    .bind(THEIRS)
    .bind(COPYING)
    .bind(NEWEST)
    .execute(&pool)
    .await
    .unwrap();
    let (url, fake) = testing::start().await;
    for hash in [OLD, NEWER, THEIRS, COPYING, NEWEST] {
        let mut status = testing::status("A", "Seeding", 100.0, true);
        status["total_size"] = json!(3_000_000_000_i64);
        status["ratio"] = json!(if hash == NEWEST { 2.0 } else { 0.5 });
        fake.lock().unwrap().torrents.insert(hash.into(), status);
    }
    let pipeline = Pipeline {
        deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
        fetcher: Fetcher::new().unwrap(),
        seedbox: None,
    };
    (pool, pipeline, fake)
}

fn free(fake: &testing::Shared, gb: f64) {
    fake.lock().unwrap().free_space = Some((gb * 1e9) as i64);
}

async fn in_deluge(fake: &testing::Shared) -> Vec<String> {
    let mut left: Vec<String> = fake.lock().unwrap().torrents.keys().cloned().collect();
    left.sort();
    left
}

#[tokio::test]
async fn nothing_is_watched_until_a_level_is_set() {
    let (pool, p, fake) = rig().await;
    free(&fake, 1.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert!(!low_on_room(&pool).await.unwrap());
    assert!(
        !fake
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c == "core.get_free_space"),
        "Deluge isn't even asked"
    );
    for wrong in ["lots", "-5", "0", "NaN"] {
        set(&pool, MIN_FREE_SETTING, wrong).await;
        assert_eq!(watch_room(&pool, &p).await.unwrap(), 0, "{wrong}");
        assert!(!low_on_room(&pool).await.unwrap(), "{wrong}");
    }
    assert_eq!(in_deluge(&fake).await.len(), 5);
}

#[tokio::test]
async fn under_the_level_admins_are_told_once_and_grabs_wait_until_theres_room() {
    let (pool, p, fake) = rig().await;
    let seen = alerts_to(&pool).await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    // Nothing of Melete's can go yet: every one is short of the ratio asked for.
    set(&pool, RATIO_SETTING, "3").await;
    free(&fake, 120.0);
    watch_room(&pool, &p).await.unwrap();
    assert!(!low_on_room(&pool).await.unwrap());
    assert!(room_finding(&pool).await.unwrap().is_none());

    free(&fake, 40.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert!(low_on_room(&pool).await.unwrap());
    watch_room(&pool, &p).await.unwrap();
    let finding = room_finding(&pool).await.unwrap().unwrap();
    assert_eq!(finding.code, "download_server_low");
    assert!(
        finding.message.contains("40.0 GB free, under the 50.0 GB"),
        "{}",
        finding.message
    );

    free(&fake, 60.0);
    watch_room(&pool, &p).await.unwrap();
    assert!(!low_on_room(&pool).await.unwrap());
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen.iter()
            .map(|(title, _)| title.as_str())
            .collect::<Vec<_>>(),
        [
            "The download server is low on room",
            "The download server has room again"
        ],
        "once each way"
    );
    assert!(seen[0].1.contains("40.0 GB free"), "{}", seen[0].1);
    assert_eq!(in_deluge(&fake).await.len(), 5, "nothing removed");

    // The level taken away: grabs go ahead at once, whatever the last check said.
    free(&fake, 10.0);
    watch_room(&pool, &p).await.unwrap();
    assert!(low_on_room(&pool).await.unwrap());
    set(&pool, MIN_FREE_SETTING, "").await;
    assert!(!low_on_room(&pool).await.unwrap());
}

#[tokio::test]
async fn makes_room_with_meletes_own_imported_torrents_oldest_first() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    // 4 GB short: two of 3 GB are removed, the oldest of Melete's own.
    free(&fake, 46.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 2);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING, NEWEST]);
    let mut removed = fake.lock().unwrap().data_removed.clone();
    removed.sort();
    assert_eq!(removed, [OLD, NEWER], "with their data");
    let marked: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, deluge_removed FROM downloads ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        marked,
        [
            (1, Some("with_data".into())),
            (2, Some("with_data".into())),
            (3, None),
            (4, None),
            (5, None)
        ]
    );
    // Still short, and only the newest of Melete's is left: it goes, never the other two.
    free(&fake, 1.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING]);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING]);
}

#[tokio::test]
async fn the_seeding_asked_for_is_kept_even_when_low() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    set(&pool, RATIO_SETTING, "1").await;
    free(&fake, 1.0);
    // Only the newest has seeded to a ratio of 1.
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(in_deluge(&fake).await, [OLD, NEWER, THEIRS, COPYING]);
    // A wait that isn't a number removes nothing more.
    set(&pool, SEED_HOURS_SETTING, "soon").await;
    set(&pool, RATIO_SETTING, "").await;
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert_eq!(in_deluge(&fake).await.len(), 4);
}

#[tokio::test]
async fn when_deluge_cant_say_nothing_changes() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    free(&fake, 60.0);
    watch_room(&pool, &p).await.unwrap();
    // Deluge answers -1: a folder it can't find.
    fake.lock().unwrap().free_space = None;
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert!(!low_on_room(&pool).await.unwrap(), "as it was");
    assert_eq!(in_deluge(&fake).await.len(), 5);
    // And the other way: low stays low.
    free(&fake, 1.0);
    set(&pool, RATIO_SETTING, "9").await;
    watch_room(&pool, &p).await.unwrap();
    fake.lock().unwrap().free_space = None;
    watch_room(&pool, &p).await.unwrap();
    assert!(low_on_room(&pool).await.unwrap(), "as it was");
}

#[tokio::test]
async fn the_room_asked_about_is_meletes_folders() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    set(&pool, FOLDER_SETTING, "/home/user/Completed/melete").await;
    free(&fake, 100.0);
    watch_room(&pool, &p).await.unwrap();
    assert_eq!(
        fake.lock().unwrap().free_space_asked,
        [json!(["/home/user/Completed/melete"])]
    );
}

#[tokio::test]
async fn while_low_a_grab_waits() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    set(&pool, RATIO_SETTING, "9").await;
    free(&fake, 1.0);
    watch_room(&pool, &p).await.unwrap();
    let release = release(&pool).await;
    let refused = grab(&pool, &p.deluge, &p.fetcher, release).await.unwrap();
    assert_eq!(refused, Err(Refused::NoRoom));
    assert!(refused.unwrap_err().to_string().contains("low on room"));
    assert!(
        !fake
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("core.add"))
    );
    set(&pool, MIN_FREE_SETTING, "").await;
    assert!(
        grab(&pool, &p.deluge, &p.fetcher, release)
            .await
            .unwrap()
            .is_ok()
    );
}

/// An accepted search result for a magnet link.
async fn release(pool: &SqlitePool) -> i64 {
    let wanted: i64 = sqlx::query_scalar(
        "INSERT INTO wanted_movies (tmdb_id, title, year, monitored, source, added_at)
         VALUES (1, 'Some Movie', 2024, 1, 'radarr', 0) RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let search: i64 = sqlx::query_scalar(
        "INSERT INTO searches (wanted_movie_id, searched_at, indexers) VALUES (?, ?, '[]') RETURNING id",
    )
    .bind(wanted)
    .bind(unix_now())
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO release_decisions (search_id, title, download_url, accepted, decision)
         VALUES (?, 'Some.Movie.2024', ?, 1, '{\"accepted\":true,\"rejections\":[]}') RETURNING id",
    )
    .bind(search)
    .bind("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x")
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn making_room_keeps_to_each_indexers_seeding() {
    let (pool, p, fake) = rig().await;
    // 1 from a private tracker asking for a ratio of 1, 2 from a public one; 5 from neither.
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at, tracker, seed_ratio)
         VALUES (1, 'Closed', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'private', 1.0),
                (2, 'Open', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'public', NULL);
         UPDATE downloads SET indexer_id = id WHERE id IN (1, 2)",
    )
    .execute(&pool)
    .await
    .unwrap();
    set(&pool, MIN_FREE_SETTING, "50").await;
    // The general wait is more than any has seeded: only the public tracker's goes.
    set(&pool, RATIO_SETTING, "9").await;
    free(&fake, 1.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(in_deluge(&fake).await, [OLD, THEIRS, COPYING, NEWEST]);
    // The private tracker's reaches its ratio: it goes too, the general wait notwithstanding.
    fake.lock().unwrap().torrents.get_mut(OLD).unwrap()["ratio"] = json!(1.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING, NEWEST]);
}

#[tokio::test]
async fn a_grab_records_the_indexer_its_result_came_from() {
    let (pool, p, _fake) = rig().await;
    let release = release(&pool).await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at)
         VALUES (7, 'Open', 'u', '', 1, '[]', '[]', '[]', 'melete', 0);
         UPDATE release_decisions SET indexer_id = 7 WHERE id = ?",
    )
    .bind(release)
    .execute(&pool)
    .await
    .unwrap();
    let download = grab(&pool, &p.deluge, &p.fetcher, release)
        .await
        .unwrap()
        .unwrap();
    let indexer: Option<i64> = sqlx::query_scalar("SELECT indexer_id FROM downloads WHERE id = ?")
        .bind(download.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(indexer, Some(7));
}

#[tokio::test]
async fn low_room_cuts_seeding_short_only_when_let_and_closest_to_its_goal_first() {
    let (pool, p, fake) = rig().await;
    // 1 from a private tracker asking for a ratio of 1, at 0.5: halfway. 2 and 5 wait for the
    // general ratio of 8: 2 at 0.5 is a sixteenth of the way, 5 at 2 a quarter.
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at, tracker, seed_ratio)
         VALUES (1, 'Closed', 'u', '', 1, '[]', '[]', '[]', 'melete', 0, 'private', 1.0);
         UPDATE downloads SET indexer_id = 1 WHERE id = 1",
    )
    .execute(&pool)
    .await
    .unwrap();
    set(&pool, MIN_FREE_SETTING, "50").await;
    set(&pool, RATIO_SETTING, "8").await;
    free(&fake, 47.0);
    // Off, the default: nothing short of its seeding goes, however low.
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert_eq!(in_deluge(&fake).await.len(), 5);

    // On: 3 GB short, the one closest to its goal goes.
    set(&pool, CUTS_SEEDING_SETTING, "on").await;
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(fake.lock().unwrap().data_removed, [OLD]);
    // 6 GB short: the next closest, then the next.
    free(&fake, 44.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 2);
    assert_eq!(fake.lock().unwrap().data_removed, [OLD, NEWEST, NEWER]);
    // Never one Melete didn't add, or one still being copied home.
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING]);
}

#[tokio::test]
async fn cutting_seeding_short_comes_after_what_has_seeded_enough() {
    let (pool, p, fake) = rig().await;
    set(&pool, MIN_FREE_SETTING, "50").await;
    set(&pool, RATIO_SETTING, "1").await;
    set(&pool, CUTS_SEEDING_SETTING, "on").await;
    // 3 GB short: the newest has seeded to a ratio of 1, so it goes and nothing is cut short.
    free(&fake, 47.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(fake.lock().unwrap().data_removed, [NEWEST]);
}

/// 1 from an indexer not set as public or private, 2 from no indexer, both done seeding as the
/// general settings ask (none) but short of a private tracker's ratio of 1 or two weeks.
async fn unknown_trackers_rig() -> (SqlitePool, Pipeline, testing::Shared) {
    let (pool, p, fake) = rig().await;
    sqlx::query(
        "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, added_at)
         VALUES (1, 'Unset', 'u', '', 1, '[]', '[]', '[]', 'melete', 0);
         UPDATE downloads SET indexer_id = 1 WHERE id = 1",
    )
    .execute(&pool)
    .await
    .unwrap();
    set(&pool, MIN_FREE_SETTING, "50").await;
    for hash in [OLD, NEWER] {
        fake.lock().unwrap().torrents.get_mut(hash).unwrap()["seeding_time"] = json!(13 * 86_400);
    }
    (pool, p, fake)
}

#[tokio::test]
async fn trackers_of_unknown_type_follow_the_general_wait_by_default() {
    let (pool, p, fake) = unknown_trackers_rig().await;
    set(&pool, UNKNOWN_TRACKERS_SETTING, "general").await;
    // 6 GB short, no general wait: both go at once, as before the choice was offered.
    free(&fake, 44.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 2);
    let mut removed = fake.lock().unwrap().data_removed.clone();
    removed.sort();
    assert_eq!(removed, [OLD, NEWER]);
}

#[tokio::test]
async fn trackers_of_unknown_type_can_wait_as_a_private_trackers_through_low_room() {
    let (pool, p, fake) = unknown_trackers_rig().await;
    set(&pool, UNKNOWN_TRACKERS_SETTING, "private").await;
    // 6 GB short: neither has a ratio of 1 or two weeks seeding, so both stay; the newest,
    // at a ratio of 2, goes.
    free(&fake, 44.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(fake.lock().unwrap().data_removed, [NEWEST]);
    // Two weeks seeding for the one from an unset indexer, a ratio of 1 for the one from none.
    fake.lock().unwrap().torrents.get_mut(OLD).unwrap()["seeding_time"] = json!(14 * 86_400);
    fake.lock().unwrap().torrents.get_mut(NEWER).unwrap()["ratio"] = json!(1.0);
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 2);
    assert_eq!(in_deluge(&fake).await, [THEIRS, COPYING]);
}

#[tokio::test]
async fn trackers_of_unknown_type_waiting_as_private_are_still_cut_short_when_let() {
    let (pool, p, fake) = unknown_trackers_rig().await;
    set(&pool, UNKNOWN_TRACKERS_SETTING, "private").await;
    set(&pool, RATIO_SETTING, "4").await;
    free(&fake, 47.0);
    // The newest, at 2 of the general ratio of 4, is short too: nothing goes.
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 0);
    // Let cut short: 3 GB short, the closest to its goal goes, 13 of the 14 days seeding.
    set(&pool, CUTS_SEEDING_SETTING, "on").await;
    assert_eq!(watch_room(&pool, &p).await.unwrap(), 1);
    assert_eq!(fake.lock().unwrap().data_removed, [OLD]);
}
