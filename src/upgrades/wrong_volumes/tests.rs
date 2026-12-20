use std::time::Duration;

use super::*;

/// A comics library at `<dir>/library` holding "Saga/Saga v01.cbz", which the library had
/// already, and v02 and v03, which comic download 5 placed (recorded as placing records them).
struct Fixture {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

const DOWNLOAD: i64 = 5;

impl Fixture {
    fn root(&self) -> PathBuf {
        self.dir.path().join("library")
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.root().join(rel)
    }

    fn trashed(&self, rel: &str) -> PathBuf {
        self.root().join(TRASH).join(DOWNLOAD.to_string()).join(rel)
    }
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'comics', 'comics', ?)")
        .bind(root.to_string_lossy())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO wanted_comics (id, title, key, manga, monitored, wants, follow_new, added_at)
             VALUES (7, 'Saga', 'saga', 0, 1, 'all', 1, 0);
         INSERT INTO downloads (id, infohash, title, wanted_comic_id, decision, state, added_at,
             updated_at, held)
         VALUES (5, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'Saga v01-v04', 7, '{}',
             'completed', 0, 0, 'Saga v04.cbz: it says it''s Paper Girls');
         INSERT INTO book_works (id, key, title) VALUES (1, 'saga', 'Saga');",
    )
    .execute(&pool)
    .await
    .unwrap();
    std::fs::create_dir_all(root.join("Saga")).unwrap();
    for (id, rel) in [
        (1, "Saga/Saga v01.cbz"),
        (2, "Saga/Saga v02.cbz"),
        (3, "Saga/Saga v03.cbz"),
    ] {
        std::fs::write(root.join(rel), format!("volume {rel}")).unwrap();
        sqlx::query(
            "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (?, 1, ?, 'cbz', 1, 0, 1, 1, 1, 1, 'Saga')",
        )
        .bind(id)
        .bind(rel)
        .execute(&pool)
        .await
        .unwrap();
    }
    for rel in ["Saga/Saga v02.cbz", "Saga/Saga v03.cbz"] {
        crate::transfer::record_placed(&pool, DOWNLOAD, &root.join(rel))
            .await
            .unwrap();
    }
    Fixture { pool, dir }
}

async fn missing(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT rel_path FROM book_editions WHERE missing_since IS NOT NULL ORDER BY rel_path",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn the_volumes_it_placed_go_to_the_trash_and_the_one_already_there_stays() {
    let f = fixture().await;
    let done = set_aside_placed(&f.pool, DOWNLOAD).await.unwrap();
    assert_eq!(done.trashed.len(), 2, "{done:?}");
    assert!(done.left.is_empty(), "{done:?}");
    for rel in ["Saga/Saga v02.cbz", "Saga/Saga v03.cbz"] {
        assert!(!f.at(rel).exists(), "{rel} left the library");
        assert_eq!(
            std::fs::read_to_string(f.trashed(rel)).unwrap(),
            format!("volume {rel}")
        );
    }
    // The library had volume 1 already: not this download's, so never touched.
    assert_eq!(
        std::fs::read_to_string(f.at("Saga/Saga v01.cbz")).unwrap(),
        "volume Saga/Saga v01.cbz"
    );
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT rel_path, trash_path, reason, download_id FROM trashed_files ORDER BY rel_path",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    let row = |rel: &str| {
        (
            rel.to_owned(),
            format!(".melete-trash/5/{rel}"),
            "wrong".to_owned(),
            DOWNLOAD,
        )
    };
    assert_eq!(rows, [row("Saga/Saga v02.cbz"), row("Saga/Saga v03.cbz")]);
    assert_eq!(
        missing(&f.pool).await,
        ["Saga/Saga v02.cbz", "Saga/Saga v03.cbz"]
    );
}

#[tokio::test]
async fn restoring_puts_a_trashed_volume_back() {
    let f = fixture().await;
    let done = set_aside_placed(&f.pool, DOWNLOAD).await.unwrap();
    assert_eq!(restore(&f.pool, done.trashed[0]).await.unwrap(), Ok(()));
    assert_eq!(
        std::fs::read_to_string(f.at("Saga/Saga v02.cbz")).unwrap(),
        "volume Saga/Saga v02.cbz"
    );
    assert!(!f.trashed("Saga/Saga v02.cbz").exists());
    assert!(
        f.trashed("Saga/Saga v03.cbz").exists(),
        "only the one asked"
    );
}

/// Changes "Saga/Saga v02.cbz" the way `how` says, after it was placed.
fn change(f: &Fixture, how: &str) {
    let at = f.at("Saga/Saga v02.cbz");
    let was = std::fs::metadata(&at).unwrap().modified().unwrap();
    let kept = f.dir.path().join("kept.cbz");
    match how {
        "size" => std::fs::write(&at, "volume Saga/Saga v02.cbz, and more").unwrap(),
        "modified" => {
            let file = std::fs::File::options().write(true).open(&at).unwrap();
            file.set_modified(was + Duration::from_secs(60)).unwrap();
        }
        "inode" => {
            // The same bytes and time in another file put at its name; the old one is kept, so
            // the new one can't reuse its inode.
            std::fs::rename(&at, &kept).unwrap();
            std::fs::write(&at, "volume Saga/Saga v02.cbz").unwrap();
            let file = std::fs::File::options().write(true).open(&at).unwrap();
            file.set_modified(was).unwrap();
        }
        "link" => {
            std::fs::rename(&at, &kept).unwrap();
            std::os::unix::fs::symlink(&kept, &at).unwrap();
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn a_placed_volume_changed_since_is_left_and_named() {
    for how in ["size", "modified", "inode", "link"] {
        let f = fixture().await;
        change(&f, how);
        let before = std::fs::symlink_metadata(f.at("Saga/Saga v02.cbz")).unwrap();
        let done = set_aside_placed(&f.pool, DOWNLOAD).await.unwrap();
        assert_eq!(done.trashed.len(), 1, "{how}: {done:?}");
        assert_eq!(
            done.left,
            ["Saga v02.cbz: it changed since it was placed, so it's left in place"],
            "{how}"
        );
        let after = std::fs::symlink_metadata(f.at("Saga/Saga v02.cbz")).unwrap();
        assert_eq!(
            (
                after.file_type().is_symlink(),
                after.len(),
                after.modified().unwrap()
            ),
            (
                before.file_type().is_symlink(),
                before.len(),
                before.modified().unwrap()
            ),
            "{how}: left as it was"
        );
        assert!(!f.trashed("Saga/Saga v02.cbz").exists(), "{how}");
        assert!(f.trashed("Saga/Saga v03.cbz").exists(), "{how}");
        assert_eq!(missing(&f.pool).await, ["Saga/Saga v03.cbz"], "{how}");
    }
}

#[tokio::test]
async fn a_path_outside_the_library_is_refused() {
    let f = fixture().await;
    // Recorded as placed outside every comics library, and through `..` from inside one.
    let outside = f.dir.path().join("Saga v04.cbz");
    std::fs::write(&outside, "not in the library").unwrap();
    let climbing = f.root().join("Saga/../../escaped.cbz");
    std::fs::write(f.dir.path().join("escaped.cbz"), "escaped").unwrap();
    for path in [&outside, &climbing] {
        crate::transfer::record_placed(&f.pool, DOWNLOAD, path)
            .await
            .unwrap();
    }
    let done = set_aside_placed(&f.pool, DOWNLOAD).await.unwrap();
    assert_eq!(done.trashed.len(), 2, "{done:?}");
    let mut left = done.left.clone();
    left.sort();
    assert_eq!(
        left,
        [
            "Saga v04.cbz: it isn't inside a comics library",
            "escaped.cbz: it isn't inside a comics library",
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        "not in the library"
    );
    assert_eq!(
        std::fs::read_to_string(f.dir.path().join("escaped.cbz")).unwrap(),
        "escaped"
    );
}

#[tokio::test]
async fn only_a_comic_downloads_volumes_are_set_aside() {
    let f = fixture().await;
    sqlx::query("UPDATE downloads SET wanted_comic_id = NULL WHERE id = ?")
        .bind(DOWNLOAD)
        .execute(&f.pool)
        .await
        .unwrap();
    let done = set_aside_placed(&f.pool, DOWNLOAD).await.unwrap();
    assert_eq!(done, VolumesSetAside::default());
    assert!(f.at("Saga/Saga v02.cbz").exists());
}
