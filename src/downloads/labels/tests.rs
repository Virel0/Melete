use serde_json::json;

use super::*;
use crate::config::Secret;
use crate::db;
use crate::deluge::testing;

const MINE: &str = "a11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const THEIRS: &str = "b11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const REMOVED: &str = "c11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const ELSEWHERE: &str = "d11bae70b2fdd9eb95b63e746f8594dce2650b0c";
const MAGNET: &str = "0123456789abcdef0123456789abcdef01234567";

async fn pipeline(seedbox: Option<crate::seedbox::Seedbox>) -> (Pipeline, testing::Shared) {
    let (url, fake) = testing::start().await;
    let pipeline = Pipeline {
        deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
        fetcher: Fetcher::new().unwrap(),
        seedbox,
    };
    (pipeline, fake)
}

/// SFTP set up with Deluge's /home/user/Completed as /Completed; never connected to.
fn seedbox() -> crate::seedbox::Seedbox {
    crate::seedbox::Seedbox::new(crate::config::Seedbox {
        host: "127.0.0.1".into(),
        port: 9,
        user: "user".into(),
        password: Secret::for_tests("pw"),
        host_key: "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into(),
        deluge_dir: "/home/user/Completed".into(),
        sftp_dir: "/Completed".into(),
    })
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

#[tokio::test]
async fn meletes_folder_must_be_one_it_can_copy_home_from() {
    let pool = db::open_in_memory().await;
    let sftp = seedbox();
    assert_eq!(folder(&pool, Some(&sftp)).await.unwrap(), None, "not set");
    for (value, with_sftp, without) in [
        (
            "/home/user/Completed/melete-watch-0123456789abcdef0123456789abcdef/sub",
            None,
            None,
        ),
        (
            "/home/user/Completed/melete/",
            Some("/home/user/Completed/melete"),
            Some("/home/user/Completed/melete"),
        ),
        (
            "/home/user/Completed",
            Some("/home/user/Completed"),
            Some("/home/user/Completed"),
        ),
        (
            "/home/user/Other/melete",
            None,
            Some("/home/user/Other/melete"),
        ),
        ("/home/user/Completed/../melete", None, None),
        ("home/user/Completed/melete", None, None),
        ("/", None, None),
        ("  ", None, None),
    ] {
        set(&pool, FOLDER_SETTING, value).await;
        assert_eq!(
            folder(&pool, Some(&sftp)).await.unwrap().as_deref(),
            with_sftp,
            "{value} with SFTP"
        );
        assert_eq!(
            folder(&pool, None).await.unwrap().as_deref(),
            without,
            "{value} without SFTP"
        );
    }
}

#[tokio::test]
async fn turns_the_plugin_on_and_makes_the_label_once() {
    let (p, fake) = pipeline(None).await;
    p.deluge
        .set_up_label(Some("/home/user/Completed/melete"))
        .await
        .unwrap();
    {
        let fake = fake.lock().unwrap();
        assert_eq!(fake.plugins, ["Label"]);
        assert_eq!(
            fake.labels.get(deluge::LABEL),
            Some(&json!({
                "apply_move_completed": true,
                "move_completed": true,
                "move_completed_path": "/home/user/Completed/melete",
            }))
        );
    }
    assert_eq!(
        p.deluge.label_set_up().await,
        Some(Some("/home/user/Completed/melete".to_owned()))
    );
    // The web UI learnt the plugin's methods by connecting again.
    assert!(
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c == "web.disconnect")
    );
    // Set up already: nothing more is asked.
    let asked = fake.lock().unwrap().calls.len();
    p.deluge
        .set_up_label(Some("/home/user/Completed/melete"))
        .await
        .unwrap();
    assert_eq!(fake.lock().unwrap().calls.len(), asked);
    // The folder cleared: the label no longer moves anything.
    p.deluge.set_up_label(None).await.unwrap();
    assert_eq!(
        fake.lock().unwrap().labels.get(deluge::LABEL),
        Some(&json!({ "apply_move_completed": false, "move_completed": false }))
    );
    assert_eq!(p.deluge.label_set_up().await, Some(None));
}

#[tokio::test]
async fn a_plugin_deluge_wont_turn_on_leaves_the_label_unset() {
    let (p, fake) = pipeline(None).await;
    fake.lock().unwrap().plugin_refused = true;
    assert!(p.deluge.set_up_label(None).await.is_err());
    assert_eq!(p.deluge.label_set_up().await, None);
}

/// Downloads: 1 added by Melete, 2 in Deluge before Melete grabbed it, 3 added by Melete and
/// removed from Deluge since, 4 added by Melete and no longer in Deluge.
async fn rig() -> (SqlitePool, Pipeline, testing::Shared) {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO downloads (id, infohash, title, decision, state, added_here, deluge_removed,
                 added_at, updated_at)
         VALUES (1, ?1, 'A', '{}', 'downloading', 1, NULL, 0, 0),
                (2, ?2, 'B', '{}', 'imported', 0, NULL, 0, 0),
                (3, ?3, 'C', '{}', 'imported', 1, 'kept_data', 0, 0),
                (4, ?4, 'D', '{}', 'completed', 1, NULL, 0, 0)",
    )
    .bind(MINE)
    .bind(THEIRS)
    .bind(REMOVED)
    .bind(ELSEWHERE)
    .execute(&pool)
    .await
    .unwrap();
    let (p, fake) = pipeline(None).await;
    for hash in [MINE, THEIRS, REMOVED] {
        fake.lock()
            .unwrap()
            .torrents
            .insert(hash.into(), testing::status("A", "Seeding", 100.0, true));
    }
    (pool, p, fake)
}

async fn labelled(pool: &SqlitePool) -> Vec<(i64, Option<String>)> {
    sqlx::query_as("SELECT id, labelled FROM downloads ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn labels_only_the_torrents_melete_added() {
    let (pool, p, fake) = rig().await;
    assert_eq!(tend_labels(&pool, &p).await.unwrap(), 1);
    assert_eq!(
        labelled(&pool).await,
        [
            (1, Some("set".into())),
            (2, None),
            (3, None),
            (4, Some("absent".into()))
        ]
    );
    {
        let fake = fake.lock().unwrap();
        assert_eq!(fake.torrents[MINE]["label"], deluge::LABEL);
        assert!(fake.torrents[THEIRS].get("label").is_none(), "not Melete's");
        assert!(
            fake.torrents[REMOVED].get("label").is_none(),
            "removed by Melete"
        );
    }
    // Asked again, nothing is labelled twice.
    let asked = fake.lock().unwrap().calls.len();
    assert_eq!(tend_labels(&pool, &p).await.unwrap(), 0);
    assert_eq!(fake.lock().unwrap().calls.len(), asked);
}

#[tokio::test]
async fn nothing_is_labelled_while_the_label_cant_be_set_up() {
    let (pool, p, fake) = rig().await;
    fake.lock().unwrap().plugin_refused = true;
    assert!(tend_labels(&pool, &p).await.is_err());
    assert!(labelled(&pool).await.iter().all(|(_, l)| l.is_none()));
    assert!(fake.lock().unwrap().torrents[MINE].get("label").is_none());
}

#[tokio::test]
async fn a_label_removed_in_deluge_is_made_again() {
    let (pool, p, fake) = rig().await;
    p.deluge.set_up_label(None).await.unwrap();
    fake.lock().unwrap().labels.clear();
    // Deluge says it doesn't know the label: nothing is labelled this time.
    assert_eq!(tend_labels(&pool, &p).await.unwrap(), 0);
    assert_eq!(
        p.deluge.label_set_up().await,
        None,
        "set up again next time"
    );
    assert_eq!(tend_labels(&pool, &p).await.unwrap(), 1);
    assert!(fake.lock().unwrap().labels.contains_key(deluge::LABEL));
}

#[tokio::test]
async fn a_grab_downloads_into_meletes_folder_with_its_label() {
    let pool = db::open_in_memory().await;
    let wanted: i64 = sqlx::query_scalar(
        "INSERT INTO wanted_movies (tmdb_id, title, year, monitored, source, added_at)
         VALUES (1, 'Some Movie', 2024, 1, 'radarr', 0) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let search: i64 = sqlx::query_scalar(
        "INSERT INTO searches (wanted_movie_id, searched_at, indexers) VALUES (?, ?, '[]') RETURNING id",
    )
    .bind(wanted)
    .bind(unix_now())
    .fetch_one(&pool)
    .await
    .unwrap();
    let release: i64 = sqlx::query_scalar(
        "INSERT INTO release_decisions (search_id, title, download_url, accepted, decision)
         VALUES (?, 'Some.Movie.2024', ?, 1, '{\"accepted\":true,\"rejections\":[]}') RETURNING id",
    )
    .bind(search)
    .bind(format!("magnet:?xt=urn:btih:{MAGNET}&dn=x"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let (p, fake) = pipeline(Some(seedbox())).await;
    set(&pool, FOLDER_SETTING, "/home/user/Completed/melete").await;
    tend_labels(&pool, &p).await.unwrap();

    let download = grab(&pool, &p.deluge, &p.fetcher, release)
        .await
        .unwrap()
        .unwrap();
    {
        let fake = fake.lock().unwrap();
        assert_eq!(
            fake.added_options[MAGNET],
            json!({ "download_location": "/home/user/Completed/melete" })
        );
        assert_eq!(fake.torrents[MAGNET]["label"], deluge::LABEL);
    }
    assert_eq!(labelled(&pool).await, [(download.id, Some("set".into()))]);
}

#[tokio::test]
async fn without_a_folder_deluge_is_told_none() {
    let (p, fake) = pipeline(None).await;
    let hash = p
        .deluge
        .add_magnet(&format!("magnet:?xt=urn:btih:{MAGNET}"))
        .await
        .unwrap();
    assert_eq!(fake.lock().unwrap().added_options[&hash], json!({}));
}

#[tokio::test]
async fn a_torrent_deluge_is_still_moving_isnt_finished() {
    let (pool, p, fake) = rig().await;
    fake.lock()
        .unwrap()
        .torrents
        .insert(MINE.into(), testing::status("A", "Moving", 100.0, true));
    refresh(&pool, &p.deluge).await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM downloads WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "downloading");
    fake.lock()
        .unwrap()
        .torrents
        .insert(MINE.into(), testing::status("A", "Seeding", 100.0, true));
    refresh(&pool, &p.deluge).await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM downloads WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "completed");
}

#[tokio::test]
async fn the_web_ui_is_made_to_connect_again_once_only() {
    let (p, fake) = pipeline(None).await;
    // The plugin is on, but the web UI never learns its methods.
    {
        let mut fake = fake.lock().unwrap();
        fake.plugins.push("Label".into());
        fake.label_broken = true;
    }
    let reconnects = |fake: &testing::Shared| {
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| *c == "web.disconnect")
            .count()
    };
    for _ in 0..3 {
        assert!(p.deluge.set_up_label(None).await.is_err());
    }
    assert_eq!(reconnects(&fake), 1);
}
