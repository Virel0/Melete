use std::path::Path;

use super::*;
use crate::library::{Library, LibraryConfig, LibraryKind, scan, scan_folder, sync_config};

fn write(root: &Path, rel: &str, contents: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

async fn library(pool: &SqlitePool, name: &str, kind: LibraryKind, root: &Path) -> Library {
    let config = LibraryConfig {
        name: name.into(),
        kind,
        path: root.into(),
    };
    sync_config(pool, &[config]).await.unwrap().remove(0)
}

async fn listed(pool: &SqlitePool) -> Vec<(Kind, String)> {
    let found = list(pool, false).await.unwrap();
    found.into_iter().map(|f| (f.kind, f.path)).collect()
}

fn of(kind: Kind, paths: &[&str]) -> Vec<(Kind, String)> {
    paths.iter().map(|p| (kind, (*p).to_owned())).collect()
}

/// Every file and folder under `dir`, with what's in each file.
fn everything(dir: &Path) -> Vec<(std::path::PathBuf, Option<Vec<u8>>)> {
    let mut all = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
                all.push((path, None));
            } else {
                let contents = std::fs::read(&path).unwrap();
                all.push((path, Some(contents)));
            }
        }
    }
    all.sort();
    all
}

#[tokio::test]
async fn a_whole_scan_notes_what_nothing_uses_and_leaves_it_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for rel in [
        "Film (2000)/Film.mkv",
        // What a library ordinarily carries.
        "Film (2000)/Film.nfo",
        "Film (2000)/Film.en.srt",
        "Film (2000)/poster.jpg",
        "Film (2000)/theme.mp3",
        "Film (2000)/Extras/Making of.mkv",
        "Film (2000)/BDMV/JAR/00000.jar",
        "Film (2000)/@eaDir/Film.mkv/SYNOVIDEO_SCREENSHOT",
        "Film (2000)/.hidden.exe",
        ".melete-trash/9/old.exe",
        // What it doesn't.
        "Film (2000)/play.exe",
        "Film (2000)/Film.mkv.part",
        "Film (2000)/film.r00",
        "Film (2000)/film.rar",
        "Film (2000)/disc.iso",
        "Film (2000)/README",
    ] {
        write(root, rel, b"something");
    }
    std::fs::create_dir_all(root.join("Gone (2001)")).unwrap();
    write(root, "Kept (2002)/.ignore", b"");
    write(root, "Kept (2002)/setup.exe", b"something");
    let before = everything(root);
    let pool = crate::db::open_in_memory().await;
    let library = library(&pool, "films", LibraryKind::Movies, root).await;
    scan(&pool, &library).await.unwrap();

    let mut expected = of(Kind::Runs, &["Film (2000)/play.exe"]);
    expected.extend(of(
        Kind::Leftover,
        &[
            "Film (2000)/Film.mkv.part",
            "Film (2000)/film.r00",
            "Film (2000)/film.rar",
        ],
    ));
    expected.extend(of(Kind::EmptyFolder, &["Gone (2001)"]));
    expected.extend(of(
        Kind::Unknown,
        &["Film (2000)/README", "Film (2000)/disc.iso"],
    ));
    assert_eq!(listed(&pool).await, expected);
    assert_eq!(everything(root), before, "nothing on disk changed");
    let first = &list(&pool, false).await.unwrap()[0];
    assert_eq!(
        (first.library.as_str(), first.why.as_str(), first.size),
        ("films", "play.exe is a program", 9)
    );
    assert_eq!(waiting(&pool).await.unwrap(), (7, 1));

    // One title folder's scan leaves the report as it was; the next whole one renews it.
    std::fs::remove_file(root.join("Film (2000)/play.exe")).unwrap();
    scan_folder(&pool, &library, "Film (2000)").await.unwrap();
    assert_eq!(listed(&pool).await, expected);
    scan(&pool, &library).await.unwrap();
    assert_eq!(listed(&pool).await, expected[1..]);
}

#[tokio::test]
async fn what_an_admin_dismisses_isnt_brought_up_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Film (2000)/Film.mkv", b"video");
    write(root, "Film (2000)/disc.iso", b"disc");
    write(root, "Film (2000)/old.zip", b"zip");
    let pool = crate::db::open_in_memory().await;
    let library = library(&pool, "films", LibraryKind::Movies, root).await;
    scan(&pool, &library).await.unwrap();
    let found = list(&pool, false).await.unwrap();
    let iso = found.iter().find(|f| f.kind == Kind::Unknown).unwrap().id;
    assert_eq!(dismiss(&pool, &[iso, 999], true).await.unwrap(), 1);
    assert_eq!(dismiss(&pool, &[iso], true).await.unwrap(), 0, "already");
    scan(&pool, &library).await.unwrap();
    assert_eq!(
        listed(&pool).await,
        of(Kind::Leftover, &["Film (2000)/old.zip"])
    );
    assert_eq!(waiting(&pool).await.unwrap(), (1, 0));
    let gone = list(&pool, true).await.unwrap();
    assert_eq!((gone.len(), gone[0].id), (1, iso));
    assert_eq!(dismiss(&pool, &[iso], false).await.unwrap(), 1);
    assert_eq!(listed(&pool).await.len(), 2);
}

#[tokio::test]
async fn media_that_cant_be_opened_is_told_from_what_isnt_media() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Archive (2000)/Archive.mkv", b"PK\x03\x04....");
    write(
        root,
        "Broken (2001)/Broken.mkv",
        b"\x1a\x45\xdf\xa3 cut short",
    );
    write(root, "Fine (2002)/Fine.mkv", b"\x1a\x45\xdf\xa3");
    let pool = crate::db::open_in_memory().await;
    let library = library(&pool, "films", LibraryKind::Movies, root).await;
    scan(&pool, &library).await.unwrap();
    // As reading them went.
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info, error)
         SELECT id, size, modified_at, 0, CASE WHEN rel_path LIKE 'Fine%' THEN '{}' END,
             CASE WHEN rel_path NOT LIKE 'Fine%' THEN 'Invalid data found' END
         FROM media_files",
    )
    .execute(&pool)
    .await
    .unwrap();
    check_unreadable(&pool).await.unwrap();
    let found = list(&pool, false).await.unwrap();
    let said: Vec<(Kind, &str)> = found.iter().map(|f| (f.kind, f.why.as_str())).collect();
    assert_eq!(
        said,
        [
            (
                Kind::NotWhatItSays,
                "Archive.mkv is an archive, not a video"
            ),
            (
                Kind::Damaged,
                "Broken.mkv can't be opened: it's damaged or cut short"
            ),
        ]
    );
    // A whole scan leaves these, which it can't see; reading the file well clears it.
    scan(&pool, &library).await.unwrap();
    assert_eq!(listed(&pool).await.len(), 2);
    sqlx::query("UPDATE media_probes SET error = NULL, info = '{}'")
        .execute(&pool)
        .await
        .unwrap();
    check_unreadable(&pool).await.unwrap();
    assert_eq!(listed(&pool).await, []);
}

#[tokio::test]
async fn a_library_full_of_unreadable_files_doesnt_keep_the_next_from_being_looked_at() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "films/Archive (2000)/Archive.mkv",
        b"PK\x03\x04....",
    );
    write(dir.path(), "music/.keep", b"");
    let pool = crate::db::open_in_memory().await;
    let config = |name: &str, kind| LibraryConfig {
        name: name.into(),
        kind,
        path: dir.path().join(name),
    };
    let both = [
        config("music", LibraryKind::Music),
        config("films", LibraryKind::Movies),
    ];
    let libraries = sync_config(&pool, &both).await.unwrap();
    let id = |name: &str| libraries.iter().find(|l| l.name == name).unwrap().id;
    assert!(id("music") < id("films"), "the full one is looked at first");
    let films = libraries.iter().find(|l| l.name == "films").unwrap();
    scan(&pool, films).await.unwrap();
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, error)
         SELECT id, size, modified_at, 0, 'Invalid data found' FROM media_files",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i <= ?)
         INSERT INTO music_tracks (library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, tagged, title)
         SELECT ?, i || '.mp3', 1, 0, 1, 1, 0, i FROM n",
    )
    .bind(LOOKED_AT)
    .bind(id("music"))
    .execute(&pool)
    .await
    .unwrap();
    check_unreadable(&pool).await.unwrap();
    assert_eq!(
        listed(&pool).await,
        of(Kind::NotWhatItSays, &["Archive (2000)/Archive.mkv"])
    );
}

#[tokio::test]
async fn music_and_books_are_looked_over_too() {
    let dir = tempfile::tempdir().unwrap();
    let pool = crate::db::open_in_memory().await;
    write(dir.path(), "Artist/Album/setup.msi", b"x");
    write(dir.path(), "Artist/Album/cover.jpg", b"x");
    write(dir.path(), "Artist/Album/disc.cue", b"x");
    let music = library(&pool, "music", LibraryKind::Music, dir.path()).await;
    scan(&pool, &music).await.unwrap();
    assert_eq!(
        listed(&pool).await,
        of(Kind::Runs, &["Artist/Album/setup.msi"])
    );

    let dir = tempfile::tempdir().unwrap();
    let pool = crate::db::open_in_memory().await;
    write(dir.path(), "Author/Title/metadata.opf", b"x");
    write(dir.path(), "Author/Title/book.lnk", b"x");
    let books = library(&pool, "books", LibraryKind::Books, dir.path()).await;
    scan(&pool, &books).await.unwrap();
    assert_eq!(
        listed(&pool).await,
        of(Kind::Runs, &["Author/Title/book.lnk"])
    );
}
