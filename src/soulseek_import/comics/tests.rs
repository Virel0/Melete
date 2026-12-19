//! Bringing comic volumes home from slskd's folder one at a time: each checked by its
//! ComicInfo or else by its name and the peer's folders, those that fit placed, and the
//! download held when one doesn't.

use super::*;
use crate::slskd::Wanted as Fetched;
use crate::soulseek_downloads::Part;

struct Rig {
    pool: SqlitePool,
    /// slskd's downloads folder.
    downloads: tempfile::TempDir,
    /// The libraries' parent: comics/.
    local: tempfile::TempDir,
}

/// A CBZ of one page whose ComicInfo says `info` (its inner XML).
fn cbz(info: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.cbz");
    let xml = format!("<?xml version=\"1.0\"?><ComicInfo>{info}</ComicInfo>");
    crate::books::archive::testing::zip(
        &path,
        &[
            ("001.png", b"not really a png"),
            ("ComicInfo.xml", xml.as_bytes()),
        ],
    );
    std::fs::read(path).unwrap()
}

/// A comics library, Berserk wanted whole in it, and finished Soulseek download 4 of `files`
/// (name, bytes) from the peer's `folder`, written into slskd's folder as slskd would; its
/// name said `volumes`.
async fn rig(folder: &str, files: &[(&str, Vec<u8>)], volumes: &str) -> Rig {
    let downloads = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let comics = local.path().join("comics");
    std::fs::create_dir_all(&comics).unwrap();
    std::fs::write(comics.join(".keep"), b"").unwrap();
    let dir = own_folder(downloads.path(), 4).join("1");
    std::fs::create_dir_all(&dir).unwrap();
    let mut fetched = Vec::new();
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).unwrap();
        fetched.push(Fetched {
            filename: format!("{folder}\\{name}"),
            size: bytes.len() as i64,
        });
    }
    let stored = Stored {
        username: "alice".into(),
        folder: folder.into(),
        parts: vec![Part {
            batch: "batch-0".into(),
            folder: String::new(),
            files: fetched,
        }],
    };
    let pool = crate::db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO libraries (id, name, kind, path) VALUES (6, 'comics', 'comics', ?);
         INSERT INTO wanted_comics (id, title, key, manga, colour, language, library_id,
             monitored, wants, follow_new, added_at)
             VALUES (7, 'Berserk', 'berserk', 1, 'either', 'en', 6, 1, 'all', 1, 0);
         INSERT INTO downloads (id, source, soulseek, title, wanted_comic_id, decision, state,
             added_at, updated_at, completed_at)
             VALUES (4, 'soulseek', ?, 'Berserk (volumes)', 7, json_object('volumes', json(?)),
                 'completed', 0, 0, 1);",
    )
    .bind(comics.to_string_lossy().into_owned())
    .bind(serde_json::to_string(&stored).unwrap())
    .bind(volumes)
    .execute(&pool)
    .await
    .unwrap();
    Rig {
        pool,
        downloads,
        local,
    }
}

impl Rig {
    async fn import(&self) {
        super::super::import(&self.pool, self.downloads.path(), None, 4)
            .await
            .unwrap();
    }

    async fn state(&self) -> (String, Option<String>, Option<String>) {
        sqlx::query_as("SELECT state, held, destination FROM downloads WHERE id = 4")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    fn comics(&self) -> PathBuf {
        self.local.path().join("comics")
    }

    fn slskd_folder(&self) -> PathBuf {
        own_folder(self.downloads.path(), 4)
    }
}

/// Every file under `dir`, relative to it, in order.
fn tree(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            found.extend(tree(&path).into_iter().map(|f| format!("{name}/{f}")));
        } else {
            found.push(name);
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn soulseek_volumes_that_fit_come_home_each_named_for_its_volume() {
    let one = cbz("<Series>Berserk</Series><Number>1</Number>");
    let r = rig(
        "@@m\\Manga\\Berserk",
        &[
            ("Berserk v01.cbz", one.clone()),
            // No ComicInfo: the peer's folder names the series.
            ("Volume 06.cbr", b"a cbr".to_vec()),
            ("Berserk v01.cbr", b"the same volume, ranked lower".to_vec()),
            ("cover.jpg", b"a picture".to_vec()),
        ],
        r#"["1","6"]"#,
    )
    .await;
    assert_eq!(next_due(&r.pool).await.unwrap(), Some(4));
    r.import().await;
    let dir = r.comics().join("Berserk");
    let (state, held, destination) = r.state().await;
    assert_eq!((state.as_str(), held), ("imported", None));
    assert_eq!(destination.as_deref(), Some(dir.to_str().unwrap()));
    assert_eq!(tree(&dir), ["Volume 01.cbz", "Volume 06.cbr"]);
    assert_eq!(std::fs::read(dir.join("Volume 01.cbz")).unwrap(), one);
    assert!(!r.slskd_folder().exists(), "its own folder in slskd's goes");
}

#[tokio::test]
async fn a_soulseek_volume_saying_its_another_is_held_and_the_others_come_home() {
    let r = rig(
        "@@m\\Berserk",
        &[
            (
                "Berserk v01.cbz",
                cbz("<Series>Berserk</Series><Number>1</Number>"),
            ),
            (
                "Berserk v03.cbz",
                cbz("<Series>Gantz</Series><Number>3</Number>"),
            ),
        ],
        r#"["1","3"]"#,
    )
    .await;
    r.import().await;
    let (state, held, destination) = r.state().await;
    assert_eq!(state, "completed");
    assert_eq!(destination, None);
    assert_eq!(held.as_deref(), Some("Volume 03.cbz: it says it's Gantz"));
    assert_eq!(
        tree(&r.comics()),
        [".keep", "Berserk/Volume 01.cbz"],
        "the volume that fits is placed; no part file is left"
    );
    assert!(
        r.slskd_folder().join("1/Berserk v03.cbz").exists(),
        "kept for an admin"
    );
    assert_eq!(next_due(&r.pool).await.unwrap(), None, "a held one waits");

    // What the "Import anyway" route does: the held volume comes home unchecked.
    sqlx::query("UPDATE downloads SET held = NULL, import_anyway = 1 WHERE id = 4")
        .execute(&r.pool)
        .await
        .unwrap();
    r.import().await;
    assert_eq!(r.state().await.0, "imported");
    assert_eq!(
        tree(&r.comics()),
        [".keep", "Berserk/Volume 01.cbz", "Berserk/Volume 03.cbz"]
    );
}

#[tokio::test]
async fn a_soulseek_volume_nothing_says_is_the_series_is_held() {
    let r = rig(
        "@@m\\Scans",
        &[("Volume 06.cbr", b"a cbr".to_vec())],
        r#"["6"]"#,
    )
    .await;
    r.import().await;
    let (state, held, _) = r.state().await;
    assert_eq!(state, "completed");
    assert_eq!(
        held.as_deref(),
        Some("Volume 06.cbr: neither it nor its name says it's Berserk")
    );
    assert_eq!(
        tree(&r.comics()),
        [".keep"],
        "nothing placed, no part file left"
    );
}

#[tokio::test]
async fn a_soulseek_download_with_no_wanted_volume_fails() {
    let r = rig(
        "@@m\\Berserk",
        &[("Berserk v01.mobi", b"m".to_vec())],
        r#"["1"]"#,
    )
    .await;
    r.import().await;
    let message: String = sqlx::query_scalar("SELECT message FROM downloads WHERE id = 4")
        .fetch_one(&r.pool)
        .await
        .unwrap();
    assert_eq!(r.state().await.0, "failed");
    assert!(
        message.contains("it holds no wanted volume in a format taken (CBZ, CBR, PDF)"),
        "{message}"
    );
    assert_eq!(tree(&r.comics()), [".keep"]);
}
