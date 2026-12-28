use super::*;
use crate::library::{Library, LibraryKind};

async fn library(pool: &SqlitePool, id: i64, path: &Path) -> Library {
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, 'books', ?)")
        .bind(id)
        .bind(format!("books-{id}"))
        .bind(path.to_string_lossy().into_owned())
        .execute(pool)
        .await
        .unwrap();
    Library {
        id,
        name: format!("books-{id}"),
        kind: LibraryKind::Books,
        path: path.to_path_buf(),
    }
}

async fn checked(pool: &SqlitePool, library: &Library) {
    health::check(pool, std::slice::from_ref(library), LIMIT)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_empty_library_waits_until_its_started() {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let books = library(&pool, 1, dir.path()).await;
    checked(&pool, &books).await;
    assert_eq!(waiting(&pool).await.unwrap()[0].name, "books-1");
    let findings = health::findings(&pool).await.unwrap();
    assert!(
        findings[0].message.contains("If the folder is new"),
        "{}",
        findings[0].message
    );
    // Nothing is copied into it.
    assert!(crate::transfer::waiting_for(dir.path()).is_some());

    assert_eq!(start(&pool, "books-1").await.unwrap(), Ok(()));
    assert!(dir.path().join(MARKER).is_file());
    assert!(waiting(&pool).await.unwrap().is_empty());
    assert!(crate::transfer::waiting_for(dir.path()).is_none());
    let down: Option<i64> =
        sqlx::query_scalar("SELECT unreachable_since FROM libraries WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(down, None);
    // The regular check agrees, and a second start has nothing to do.
    checked(&pool, &books).await;
    assert!(health::down_at(dir.path()).is_none());
    assert_eq!(
        start(&pool, "books-1").await.unwrap(),
        Err(Refused::NotEmpty)
    );

    // Its share unmounted: the hidden file goes with it, and it's protected as before.
    std::fs::remove_file(dir.path().join(MARKER)).unwrap();
    checked(&pool, &books).await;
    assert!(crate::transfer::waiting_for(dir.path()).is_some());
}

#[tokio::test]
async fn a_library_that_had_files_is_never_started_empty() {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    let films = library(&pool, 1, dir.path()).await;
    // Even when all it had is long gone.
    sqlx::query(
        "INSERT INTO movies (library_id, rel_path, parsed_title, seen_generation, missing_since)
         VALUES (1, 'Dune (2021)', 'Dune', 1, 5)",
    )
    .execute(&pool)
    .await
    .unwrap();
    checked(&pool, &films).await;
    assert!(waiting(&pool).await.unwrap().is_empty());
    assert_eq!(
        start(&pool, "books-1").await.unwrap(),
        Err(Refused::HadFiles)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let findings = health::findings(&pool).await.unwrap();
    assert!(findings[0].message.contains("hasn't responded"));
}

#[tokio::test]
async fn a_folder_that_cant_be_used_says_why() {
    let pool = crate::db::open_in_memory().await;
    assert_eq!(start(&pool, "none").await.unwrap(), Err(Refused::NotFound));

    let gone = tempfile::tempdir().unwrap().path().join("gone");
    library(&pool, 1, &gone).await;
    let refused = start(&pool, "books-1").await.unwrap().unwrap_err();
    assert!(matches!(&refused, Refused::Folder(why) if why.contains("can't be read")));

    let full = tempfile::tempdir().unwrap();
    std::fs::write(full.path().join("Dune.epub"), b"x").unwrap();
    library(&pool, 2, full.path()).await;
    assert_eq!(
        start(&pool, "books-2").await.unwrap(),
        Err(Refused::NotEmpty)
    );
    assert!(!full.path().join(MARKER).exists());
}
