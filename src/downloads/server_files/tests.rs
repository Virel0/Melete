use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::config::{self, Secret};
use crate::db;
use crate::deluge::testing;

/// Melete's torrent in its folder, with its label.
const MINE: &str = "a11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// Someone else's torrent, without the label, also saving into Melete's folder.
const THEIRS: &str = "e11bae70b2fdd9eb95b63e746f8594dce2650b0c";
/// Melete's folder, as Deluge names it.
const OWN: &str = "/home/user/Completed/melete";

struct Rig {
    pool: SqlitePool,
    pipeline: Pipeline,
    fake: testing::Shared,
    /// The SFTP server's root: `Completed/melete` is Melete's folder.
    remote: tempfile::TempDir,
    _server: crate::seedbox::testing::Running,
}

impl Rig {
    fn at(&self, path: &str) -> PathBuf {
        self.remote.path().join(path)
    }

    async fn tidy(&self) -> usize {
        tidy_folder(&self.pool, &self.pipeline).await.unwrap()
    }

    async fn listed(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT name FROM download_server_files ORDER BY name")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// Lists everything as found two days ago, so what's unchanged for a week is due.
    async fn listed_long_ago(&self) {
        sqlx::query("UPDATE download_server_files SET listed_at = listed_at - 2 * 86400")
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

/// Sets when `path` last changed to `days` ago, a link as itself.
fn age(path: &Path, days: i64) {
    let at = unix_now() - days * 86_400;
    let done = std::process::Command::new("touch")
        .args(["-h", "-d", &format!("@{at}")])
        .arg(path)
        .status()
        .unwrap();
    assert!(done.success());
}

/// Writes a file, `days` old.
fn file(path: &Path, days: i64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"data").unwrap();
    age(path, days);
}

/// Melete's folder on the download server, with:
/// - `Held/`, Melete's torrent's, and `Theirs.mkv`, someone else's torrent's, both a month old;
/// - `.<MINE>.parts`, libtorrent's for Melete's torrent;
/// - `Old/`, a month old and no torrent's;
/// - `Fresh/`, a month old but with a file changed an hour ago, no torrent's;
/// - `Linked/`, a month old, no torrent's, holding a link to `Completed/Outside/` beside it;
/// - and beside Melete's folder, `Completed/Outside/` and `Completed/Sibling.mkv`, a month old.
async fn rig() -> Rig {
    let remote = tempfile::tempdir().unwrap();
    let at = |p: &str| remote.path().join(p);
    file(&at("Completed/melete/Held/Held.mkv"), 30);
    file(&at("Completed/melete/Theirs.mkv"), 30);
    file(&at(&format!("Completed/melete/.{MINE}.parts")), 30);
    file(&at("Completed/melete/Old/Old.mkv"), 30);
    file(&at("Completed/melete/Fresh/Fresh.mkv"), 0);
    file(&at("Completed/Outside/Outside.mkv"), 30);
    file(&at("Completed/Sibling.mkv"), 30);
    std::fs::create_dir_all(at("Completed/melete/Linked")).unwrap();
    std::os::unix::fs::symlink(at("Completed/Outside"), at("Completed/melete/Linked/out")).unwrap();
    for path in [
        "Completed/melete/Linked/out",
        "Completed/melete/Linked",
        "Completed/melete/Held",
        "Completed/melete/Old",
        "Completed/melete/Fresh",
        "Completed/Outside",
    ] {
        age(&at(path), 30);
    }
    let server = crate::seedbox::testing::start(remote.path()).await;
    let seedbox = crate::seedbox::Seedbox::new(config::Seedbox {
        host: "127.0.0.1".into(),
        port: server.port,
        user: "user".into(),
        password: Secret::for_tests("pw"),
        host_key: server.fingerprint.clone(),
        deluge_dir: "/home/user/Completed".into(),
        sftp_dir: "/Completed".into(),
    });
    let (url, fake) = testing::start().await;
    {
        let mut fake = fake.lock().unwrap();
        let mut mine = testing::status("Held", "Seeding", 100.0, true);
        mine["save_path"] = json!(OWN);
        mine["files"] = json!([{ "index": 0, "path": "Held/Held.mkv", "size": 4, "offset": 0 }]);
        fake.torrents.insert(MINE.into(), mine);
        let mut theirs = testing::status("Theirs.mkv", "Seeding", 100.0, true);
        theirs["save_path"] = json!(format!("{OWN}/"));
        theirs["files"] = json!([{ "index": 0, "path": "Theirs.mkv", "size": 4, "offset": 0 }]);
        fake.torrents.insert(THEIRS.into(), theirs);
    }
    let pool = db::open_in_memory().await;
    set(&pool, OWN).await;
    let pipeline = Pipeline {
        deluge: deluge::Client::new(&url, Secret::for_tests("pw")).unwrap(),
        fetcher: Fetcher::new().unwrap(),
        seedbox: Some(seedbox),
    };
    Rig {
        pool,
        pipeline,
        fake,
        remote,
        _server: server,
    }
}

/// Everything that must stay whatever happens: what torrents hold, and what's outside
/// Melete's folder, the link's target included.
fn kept_whatever_happens(rig: &Rig) {
    for path in [
        "Completed/melete/Held/Held.mkv",
        "Completed/melete/Theirs.mkv",
        &format!("Completed/melete/.{MINE}.parts"),
        "Completed/Outside/Outside.mkv",
        "Completed/Sibling.mkv",
    ] {
        assert_eq!(std::fs::read(rig.at(path)).unwrap(), b"data", "{path}");
    }
}

#[tokio::test]
async fn leftovers_no_torrent_holds_are_listed_then_removed_once_untouched_for_a_week() {
    let rig = rig().await;
    assert_eq!(rig.tidy().await, 0, "listed for a day first");
    assert_eq!(rig.listed().await, ["Fresh", "Linked", "Old"]);
    let finding = server_files_finding(&rig.pool).await.unwrap().unwrap();
    assert_eq!(finding.code, "download_server_files");
    assert_eq!(finding.count, 3);
    assert!(
        finding
            .message
            .starts_with("In Melete's folder on the download server, 3 files or folders no torrent in Deluge holds: Linked (goes on "),
        "{}",
        finding.message
    );

    rig.listed_long_ago().await;
    assert_eq!(rig.tidy().await, 2);
    assert!(!rig.at("Completed/melete/Old").exists());
    assert!(
        std::fs::symlink_metadata(rig.at("Completed/melete/Linked")).is_err(),
        "the link went as itself"
    );
    assert!(
        rig.at("Completed/melete/Fresh/Fresh.mkv").exists(),
        "changed within the week"
    );
    assert_eq!(rig.listed().await, ["Fresh"]);
    kept_whatever_happens(&rig);

    // Once nothing in it has changed for a week, it goes too.
    age(&rig.at("Completed/melete/Fresh/Fresh.mkv"), 8);
    assert_eq!(rig.tidy().await, 1);
    assert!(rig.listed().await.is_empty());
    assert!(server_files_finding(&rig.pool).await.unwrap().is_none());
    kept_whatever_happens(&rig);
}

#[tokio::test]
async fn without_a_folder_of_its_own_nothing_is_looked_at_or_removed() {
    let rig = rig().await;
    rig.tidy().await;
    rig.listed_long_ago().await;
    set(&rig.pool, "").await;
    assert_eq!(rig.tidy().await, 0);
    assert!(rig.listed().await.is_empty());
    assert!(rig.at("Completed/melete/Old/Old.mkv").exists());

    // Nor without SFTP.
    let rig = Rig {
        pipeline: Pipeline {
            seedbox: None,
            ..rig.pipeline
        },
        ..rig
    };
    set(&rig.pool, OWN).await;
    assert_eq!(rig.tidy().await, 0);
    assert!(rig.listed().await.is_empty());
    assert!(rig.at("Completed/melete/Old/Old.mkv").exists());
}

#[tokio::test]
async fn a_folder_that_is_a_link_is_left_alone() {
    let rig = rig().await;
    std::fs::rename(rig.at("Completed/melete"), rig.at("Completed/elsewhere")).unwrap();
    std::os::unix::fs::symlink(rig.at("Completed/elsewhere"), rig.at("Completed/melete")).unwrap();
    rig.tidy().await;
    assert!(rig.listed().await.is_empty());
    sqlx::query(
        "INSERT INTO download_server_files (name, changed_at, listed_at) VALUES ('Old', 0, 0)",
    )
    .execute(&rig.pool)
    .await
    .unwrap();
    assert_eq!(rig.tidy().await, 0);
    assert!(rig.at("Completed/elsewhere/Old/Old.mkv").exists());
}

#[tokio::test]
async fn nothing_goes_while_deluge_lists_nothing_or_moves_files() {
    let rig = rig().await;
    rig.tidy().await;
    rig.listed_long_ago().await;
    let all = std::mem::take(&mut rig.fake.lock().unwrap().torrents);
    assert_eq!(rig.tidy().await, 0, "its daemon may be starting");
    assert_eq!(
        rig.listed().await,
        ["Fresh", "Linked", "Old"],
        "the list stays"
    );

    rig.fake.lock().unwrap().torrents = all;
    rig.fake.lock().unwrap().torrents.get_mut(THEIRS).unwrap()["state"] = json!("Moving");
    assert_eq!(
        rig.tidy().await,
        0,
        "files on their way in look like no torrent's"
    );
    assert!(rig.at("Completed/melete/Old/Old.mkv").exists());
    kept_whatever_happens(&rig);
}

#[test]
fn what_torrents_hold_is_worked_out_from_their_paths() {
    let holding = |save: &str, name: &str, files: &[&str]| deluge::Holding {
        save_path: save.into(),
        name: name.into(),
        state: "Seeding".into(),
        files: files
            .iter()
            .map(|p| deluge::TorrentFile {
                path: (*p).into(),
                size: 1,
            })
            .collect(),
    };
    let one = |t: deluge::Holding| HashMap::from([(MINE.to_owned(), t)]);
    let names = |set: Option<HashSet<String>>| {
        let mut v: Vec<String> = set.unwrap().into_iter().collect();
        v.sort();
        v
    };
    // In a folder inside Melete's: that folder.
    assert_eq!(
        names(held(
            OWN,
            &one(holding(&format!("{OWN}/sub"), "A", &["A/a.mkv"]))
        )),
        ["sub"]
    );
    // Elsewhere: nothing in Melete's folder.
    assert!(
        names(held(
            OWN,
            &one(holding("/home/user/Completed", "B", &["B/b.mkv"]))
        ))
        .is_empty()
    );
    // A magnet without its files yet: its name.
    assert_eq!(
        names(held(OWN, &one(holding(OWN, "C", &[])))),
        [format!(".{MINE}.parts"), "C".into()]
    );
    // One holding the folder itself: nothing can be told apart.
    assert!(
        held(
            OWN,
            &one(holding("/home/user/Completed", "melete", &["melete/x.mkv"]))
        )
        .is_none()
    );
}

/// Sets Melete's folder; empty, unsets it.
async fn set(pool: &SqlitePool, folder: &str) {
    if folder.is_empty() {
        sqlx::query("DELETE FROM settings WHERE name = ?")
            .bind(FOLDER_SETTING)
            .execute(pool)
            .await
            .unwrap();
        return;
    }
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(FOLDER_SETTING)
    .bind(folder)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn files_a_download_of_meletes_may_still_read_are_never_leftovers() {
    let rig = rig().await;
    // None of these is in Deluge any more; each is a month old.
    for (id, name, state, removed) in [
        (1, "Pack.S01-S05", "imported", Some("kept_data")),
        (2, "Copying", "transferring", None),
        (3, "Retried", "failed", None),
        (4, "Cleared", "imported", Some("with_data")),
    ] {
        let dir = rig.at(&format!("Completed/melete/{name}"));
        file(&dir.join(format!("{name}.mkv")), 30);
        age(&dir, 30);
        sqlx::query(
            "INSERT INTO downloads (id, infohash, title, decision, state, added_here, save_path,
                     name, files, deluge_removed, added_at, updated_at)
             VALUES (?, lower(hex(randomblob(20))), ?, '{}', ?, 1, ?, ?, json_array(json_object(
                     'path', ? || '/' || ? || '.mkv', 'size', 4)), ?, 0, 0)",
        )
        .bind(id)
        .bind(name)
        .bind(state)
        .bind(OWN)
        .bind(name)
        .bind(name)
        .bind(name)
        .bind(removed)
        .execute(&rig.pool)
        .await
        .unwrap();
    }
    rig.tidy().await;
    assert_eq!(rig.listed().await, ["Cleared", "Fresh", "Linked", "Old"]);
    rig.listed_long_ago().await;
    assert_eq!(rig.tidy().await, 3);
    for name in ["Pack.S01-S05", "Copying", "Retried"] {
        assert!(
            rig.at(&format!("Completed/melete/{name}/{name}.mkv"))
                .exists(),
            "{name} stays"
        );
    }
    assert!(
        !rig.at("Completed/melete/Cleared").exists(),
        "removed with its data: it goes"
    );
    assert!(
        !rig.at("Completed/melete/Old").exists(),
        "no download has it: it goes"
    );
    kept_whatever_happens(&rig);

    // Taken off the list, its files are no download's any more: they go once a week untouched.
    sqlx::query("DELETE FROM downloads WHERE id = 2")
        .execute(&rig.pool)
        .await
        .unwrap();
    rig.tidy().await;
    rig.listed_long_ago().await;
    assert_eq!(rig.tidy().await, 1);
    assert!(!rig.at("Completed/melete/Copying").exists());
    assert!(
        rig.at("Completed/melete/Pack.S01-S05/Pack.S01-S05.mkv")
            .exists()
    );
}

#[tokio::test]
async fn general_cleanup_forgets_a_stale_watch_directory_without_touching_its_files() {
    let rig = rig().await;
    let name = "melete-watch-0123456789abcdef0123456789abcdef";
    let folder = rig.at(&format!("Completed/melete/{name}"));
    let video = folder.join("movie.mkv");
    file(&video, 30);
    age(&folder, 30);
    sqlx::query("INSERT INTO download_server_files(name,changed_at,listed_at) VALUES(?,0,0)")
        .bind(name)
        .execute(&rig.pool)
        .await
        .unwrap();
    rig.tidy().await;
    assert!(!rig.listed().await.iter().any(|s| s == name));
    rig.listed_long_ago().await;
    rig.tidy().await;
    assert_eq!(std::fs::read(video).unwrap(), b"data");
}
