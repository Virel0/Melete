use super::*;

/// `n` bytes counting up, wrapping at 251, so no two samples are alike.
fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn written(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

#[test]
fn the_partial_md5_is_koreaders() {
    let dir = tempfile::tempdir().unwrap();
    // Smaller than one sample: the MD5 of the whole file.
    let small = written(dir.path(), "small", &bytes(100));
    assert_eq!(
        partial_md5(&small).unwrap(),
        "7acedd1a84a4cfcb6e7a16003242945e"
    );
    // The samples at 0, 1 KiB and 4 KiB (cut short by the end), and none at 16 KiB.
    let middling = written(dir.path(), "middling", &bytes(5_000));
    assert_eq!(
        partial_md5(&middling).unwrap(),
        "e77dcca7f22a949ae8492c260ca19f32"
    );
    // Up to the sample at 64 KiB.
    let larger = written(dir.path(), "larger", &bytes(70_000));
    assert_eq!(
        partial_md5(&larger).unwrap(),
        "f34024643c82aec13b2fd5eb2842658a"
    );
    assert_eq!(
        (0..SAMPLES).map(sample_at).collect::<Vec<_>>(),
        [
            0,
            1 << 10,
            1 << 12,
            1 << 14,
            1 << 16,
            1 << 18,
            1 << 20,
            1 << 22,
            1 << 24,
            1 << 26,
            1 << 28,
            1 << 30
        ]
    );
}

#[test]
fn a_document_is_32_hex_digits() {
    assert!(is_document("7acedd1a84a4cfcb6e7a16003242945e"));
    assert!(is_document("7ACEDD1A84A4CFCB6E7A16003242945E"));
    for not in [
        "",
        "7acedd1a",
        "7acedd1a84a4cfcb6e7a16003242945g",
        "../../etc/passwd",
    ] {
        assert!(!is_document(not), "{not}");
    }
}

/// A books library (1) with Dune's EPUB and a comics library (2) with Saga's CBZ, both on disk.
async fn libraries(dir: &Path) -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    for (id, kind) in [(1, "books"), (2, "comics")] {
        std::fs::create_dir_all(dir.join(kind)).unwrap();
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(kind)
            .bind(kind)
            .bind(dir.join(kind).to_string_lossy())
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO book_works (id, key, title) VALUES (1, 'dune', 'Dune'), (2, 'saga', 'Saga')",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (id, library, rel, format, data) in [
        (1, 1, "books/Dune.epub", "epub", bytes(3_000)),
        (2, 2, "comics/Saga v01.cbz", "cbz", bytes(9_000)),
    ] {
        written(dir, rel, &data);
        sqlx::query(
            "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (?, ?, ?, ?, ?, 0, 1, 1, 1, ?, 'x')",
        )
        .bind(id)
        .bind(library)
        .bind(rel.split_once('/').unwrap().1)
        .bind(format)
        .bind(data.len() as i64)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    }
    pool
}

#[tokio::test]
async fn a_document_is_found_among_the_files_its_reader_may_see() {
    let dir = tempfile::tempdir().unwrap();
    let pool = libraries(dir.path()).await;
    let dune = partial_md5(&dir.path().join("books/Dune.epub")).unwrap();
    let saga = partial_md5(&dir.path().join("comics/Saga v01.cbz")).unwrap();
    let everything = Access::everything();
    assert_eq!(
        edition_named(&pool, &everything, &dune).await.unwrap(),
        Some((1, "epub".to_owned()))
    );
    assert_eq!(
        edition_named(&pool, &everything, &saga.to_ascii_uppercase())
            .await
            .unwrap(),
        Some((2, "cbz".to_owned()))
    );
    // Read once, and kept.
    let named: i64 = sqlx::query_scalar("SELECT count(*) FROM koreader_documents")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(named, 2);
    // Someone who may see only the books library never finds the comic.
    let books_only = Access::limited(Some(vec![1]), None);
    assert_eq!(
        edition_named(&pool, &books_only, &saga).await.unwrap(),
        None
    );
    assert!(
        edition_named(&pool, &books_only, &dune)
            .await
            .unwrap()
            .is_some()
    );
    // An unknown document is none of them.
    let unknown = "0123456789abcdef0123456789abcdef";
    assert_eq!(
        edition_named(&pool, &everything, unknown).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_file_changed_since_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let pool = libraries(dir.path()).await;
    let before = partial_md5(&dir.path().join("books/Dune.epub")).unwrap();
    let everything = Access::everything();
    assert!(
        edition_named(&pool, &everything, &before)
            .await
            .unwrap()
            .is_some()
    );
    // A rescan saw a new file there.
    let after = bytes(4_000).into_iter().rev().collect::<Vec<_>>();
    written(dir.path(), "books/Dune.epub", &after);
    sqlx::query("UPDATE book_editions SET size = 4000, modified_at = 1 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let now = partial_md5(&dir.path().join("books/Dune.epub")).unwrap();
    assert_eq!(
        edition_named(&pool, &everything, &before).await.unwrap(),
        None
    );
    assert_eq!(
        edition_named(&pool, &everything, &now).await.unwrap(),
        Some((1, "epub".to_owned()))
    );
}
