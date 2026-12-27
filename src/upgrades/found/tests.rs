use std::os::unix::fs::symlink;

use super::*;
use crate::library::odd::{self, Finding};
use crate::library::{LibraryConfig, LibraryKind, scan, sync_config};

struct Films {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

/// A movies library with `files` in it, scanned.
async fn films(files: &[&str]) -> Films {
    let dir = tempfile::tempdir().unwrap();
    for rel in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rel).unwrap();
    }
    let films = Films {
        pool: crate::db::open_in_memory().await,
        dir,
    };
    films.scan().await;
    films
}

impl Films {
    async fn scan(&self) {
        let config = LibraryConfig {
            name: "films".into(),
            kind: LibraryKind::Movies,
            path: self.dir.path().into(),
        };
        let library = sync_config(&self.pool, &[config]).await.unwrap().remove(0);
        scan(&self.pool, &library).await.unwrap();
    }

    async fn found(&self) -> Vec<Finding> {
        odd::list(&self.pool, false).await.unwrap()
    }

    async fn id(&self, path: &str) -> i64 {
        let found = self.found().await;
        found.iter().find(|f| f.path == path).unwrap().id
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }
}

#[tokio::test]
async fn picked_files_go_to_the_trash_and_come_back() {
    let films = films(&[
        "Film (2000)/Film.mkv",
        "Film (2000)/film.rar",
        "Film (2000)/play.exe",
        "Film (2000)/sub/play.exe",
    ])
    .await;
    let ids = [
        films.id("Film (2000)/play.exe").await,
        films.id("Film (2000)/sub/play.exe").await,
        9_999,
    ];
    let done = trash_found(&films.pool, &ids).await.unwrap();
    assert_eq!((done.moved, done.size, done.left.len()), (2, 44, 0));
    // Only what was picked went, whole, and it's out of the report.
    assert!(!films.at("Film (2000)/play.exe").exists());
    assert!(films.at("Film (2000)/Film.mkv").exists());
    let left: Vec<String> = films.found().await.into_iter().map(|f| f.path).collect();
    assert_eq!(left, ["Film (2000)/film.rar"]);
    let trash = list(&films.pool).await.unwrap();
    assert_eq!(trash.len(), 2);
    for entry in &trash {
        assert_eq!(
            (entry.reason.as_str(), entry.download_id),
            ("removed", None)
        );
        assert!(entry.trash_path.starts_with(".melete-trash/found-"));
        let kept = std::fs::read_to_string(films.at(&entry.trash_path)).unwrap();
        assert_eq!(kept, entry.rel_path);
    }

    for entry in &trash {
        assert_eq!(restore(&films.pool, entry.id).await.unwrap(), Ok(()));
    }
    assert!(films.at("Film (2000)/sub/play.exe").exists());
    films.scan().await;
    assert_eq!(films.found().await.len(), 3);
}

#[tokio::test]
async fn what_isnt_the_noted_file_any_more_stays() {
    let films = films(&[
        "Film (2000)/Film.mkv",
        "Film (2000)/bigger.exe",
        "Film (2000)/newer.exe",
        "Film (2000)/gone.exe",
        "Film (2000)/link.exe",
        "Film (2000)/old.exe",
        "Film (2000)/fine.exe",
        "Moved (2001)/away.exe",
    ])
    .await;
    std::fs::create_dir(films.at("Empty (2002)")).unwrap();
    films.scan().await;
    let mut ids = Vec::new();
    for path in [
        "Film (2000)/bigger.exe",
        "Film (2000)/newer.exe",
        "Film (2000)/gone.exe",
        "Film (2000)/link.exe",
        "Film (2000)/old.exe",
        "Moved (2001)/away.exe",
        "Empty (2002)",
        "Film (2000)/fine.exe",
    ] {
        ids.push(films.id(path).await);
    }
    std::fs::write(
        films.at("Film (2000)/bigger.exe"),
        "still being written to, and longer",
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(films.at("Film (2000)/newer.exe"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    std::fs::remove_file(films.at("Film (2000)/gone.exe")).unwrap();
    // A link to a file of the same size and age.
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("link.exe");
    std::fs::rename(films.at("Film (2000)/link.exe"), &real).unwrap();
    symlink(&real, films.at("Film (2000)/link.exe")).unwrap();
    // Its whole folder, the same file in it, now outside the library.
    let outside = elsewhere.path().join("Moved (2001)");
    std::fs::rename(films.at("Moved (2001)"), &outside).unwrap();
    symlink(&outside, films.at("Moved (2001)")).unwrap();
    // Noted before when it was changed was kept.
    sqlx::query("UPDATE library_findings SET modified_at = NULL WHERE rel_path LIKE '%/old.exe'")
        .execute(&films.pool)
        .await
        .unwrap();

    let done = trash_found(&films.pool, &ids).await.unwrap();
    assert_eq!(done.moved, 1, "the rest go on: {done:?}");
    assert_eq!(
        done.left[0].why,
        "it has changed since it was noted; scan its library again"
    );
    assert_eq!(done.left[2].why, "it isn't there any more");
    let left: Vec<i64> = done.left.iter().map(|l| l.id).collect();
    assert_eq!(left, ids[..7]);
    assert!(real.exists() && outside.join("away.exe").exists());
    assert!(films.at("Film (2000)/bigger.exe").exists());
    assert!(films.at("Film (2000)/newer.exe").exists());
    assert!(films.at("Film (2000)/old.exe").exists());
    assert!(films.at("Empty (2002)").is_dir());
    assert_eq!(list(&films.pool).await.unwrap().len(), 1);
    assert_eq!(films.found().await.len(), 7);
}

#[tokio::test]
async fn a_video_that_cant_be_opened_is_gone_from_its_title() {
    let films = films(&["Film (2000)/Film.mkv", "Other (2001)/Other.mkv"]).await;
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, error)
         SELECT id, size, modified_at, 1, 'unreadable' FROM media_files",
    )
    .execute(&films.pool)
    .await
    .unwrap();
    odd::check_unreadable(&films.pool).await.unwrap();
    let id = films.id("Film (2000)/Film.mkv").await;
    let done = trash_found(&films.pool, &[id]).await.unwrap();
    assert_eq!((done.moved, done.left.len()), (1, 0), "{done:?}");
    let here: Vec<String> =
        sqlx::query_scalar("SELECT rel_path FROM media_files WHERE missing_since IS NULL")
            .fetch_all(&films.pool)
            .await
            .unwrap();
    assert_eq!(here, ["Other (2001)/Other.mkv"]);
}

#[tokio::test]
async fn a_library_that_cant_be_written_keeps_its_file() {
    use std::os::unix::fs::PermissionsExt;
    let films = films(&["Film (2000)/play.exe"]).await;
    let id = films.id("Film (2000)/play.exe").await;
    let root = films.dir.path();
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes anyway, in a container that runs the tests as it.
    let refused = std::fs::create_dir(root.join("probe")).is_err();
    let done = trash_found(&films.pool, &[id]).await.unwrap();
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).unwrap();
    if refused {
        assert_eq!((done.moved, done.left.len()), (0, 1));
        assert!(films.at("Film (2000)/play.exe").exists());
        assert!(list(&films.pool).await.unwrap().is_empty());
        assert_eq!(films.found().await.len(), 1);
    }
}
