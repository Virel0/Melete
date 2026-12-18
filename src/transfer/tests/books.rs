//! Bringing ebooks and audiobooks home: checked against the wanted book by what their files
//! say, held for an admin when they don't fit, and brought home unchecked when one says so.

use super::*;

impl Rig {
    /// A books and an audiobooks library, Dune wanted in each, and a finished download for the
    /// wanted `kind` of `files`.
    async fn book_download(&self, kind: &str, files: &str) -> i64 {
        for (id, name) in [(4, "books"), (5, "audiobooks")] {
            let dir = self.local.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(".keep"), b"").unwrap();
            sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
                .bind(id)
                .bind(name)
                .bind(name)
                .bind(dir.to_string_lossy().into_owned())
                .execute(&self.pool)
                .await
                .unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO wanted_books (id, kind, title, author, key, language, library_id,
                 monitored, added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 'en', 4, 1, 0),
                    (5, 'audiobook', 'Dune', 'Frank Herbert', 'name:dune', 'en', 5, 1, 0);",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO downloads (infohash, title, wanted_book_id, decision, state, save_path,
                 files, added_at, updated_at, completed_at)
             VALUES (lower(hex(randomblob(20))), 'Frank Herbert - Dune', ?, '{}', 'completed',
                 '/home/user/Completed', ?, 0, 0, 0)
             RETURNING id",
        )
        .bind(if kind == "book" { 4 } else { 5 })
        .bind(files)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn held(&self, id: i64) -> Option<String> {
        sqlx::query_scalar("SELECT held FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

/// An EPUB saying it's `title` by `author`, in English.
fn epub(title: &str, author: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.epub");
    crate::books::epub::testing::epub(
        &path,
        &format!(
            "<dc:title>{title}</dc:title><dc:creator>{author}</dc:creator>
             <dc:language>en</dc:language>"
        ),
        &[],
    );
    std::fs::read(path).unwrap()
}

#[tokio::test]
async fn a_book_that_says_its_the_one_wanted_is_brought_home_named_for_it() {
    let r = rig().await;
    let book = epub("Dune", "Frank Herbert");
    let files = r.seed(&[
        ("Frank Herbert - Dune/dune_v2_retail.epub", book.clone()),
        ("Frank Herbert - Dune/Dune.mobi", data(500, 1)),
        ("Frank Herbert - Dune/cover.jpg", b"jpg".to_vec()),
    ]);
    let id = r.book_download("book", &files).await;
    assert_eq!(next_due(&r.pool).await.unwrap(), Some(id));
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();

    let dir = r.local.path().join("books/Frank Herbert/Dune");
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(destination.as_deref(), Some(dir.to_str().unwrap()));
    assert_eq!(tree(&dir), ["Dune.epub"], "one EPUB, no MOBI, no cover");
    assert_eq!(std::fs::read(dir.join("Dune.epub")).unwrap(), book);
    assert_eq!(r.held(id).await, None);
}

#[tokio::test]
async fn a_book_saying_its_another_is_held_until_an_admin_says_import_anyway() {
    let r = rig().await;
    let book = epub("Children of Dune", "Frank Herbert");
    let files = r.seed(&[("Dune/Dune.epub", book.clone())]);
    let id = r.book_download("book", &files).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();

    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(state, "completed");
    assert_eq!(destination, None);
    assert_eq!(
        r.held(id).await.as_deref(),
        Some("it says it's \"Children of Dune\" by Frank Herbert")
    );
    assert!(
        message
            .unwrap()
            .starts_with("held for an admin: it says it's"),
        "the admin is told why and what to choose"
    );
    let books = r.local.path().join("books");
    assert_eq!(
        tree(&books),
        [".keep"],
        "no part file or folder left behind"
    );
    assert_eq!(
        next_due(&r.pool).await.unwrap(),
        None,
        "a held one isn't tried again"
    );
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    assert_eq!(
        tree(&books),
        [".keep"],
        "nor brought home if asked to directly"
    );

    // What the "Import anyway" route does.
    sqlx::query("UPDATE downloads SET held = NULL, import_anyway = 1, attempts = 0 WHERE id = ?")
        .bind(id)
        .execute(&r.pool)
        .await
        .unwrap();
    assert_eq!(next_due(&r.pool).await.unwrap(), Some(id));
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        std::fs::read(books.join("Frank Herbert/Dune/Dune.epub")).unwrap(),
        book
    );
}

#[tokio::test]
async fn a_book_that_cant_be_read_or_says_nothing_is_held() {
    let r = rig().await;
    let files = r.seed(&[("Dune/Dune.epub", data(2_000, 3))]);
    let id = r.book_download("book", &files).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    assert!(
        r.held(id)
            .await
            .is_some_and(|why| why.starts_with("its EPUB can't be read")),
        "{:?}",
        r.state(id).await
    );
    assert_eq!(tree(&r.local.path().join("books")), [".keep"]);
}

/// An MP3 tone tagged as `album` by `artist`.
fn mp3(dir: &Path, album: &str, artist: &str) -> Vec<u8> {
    let path = dir.join("tone.mp3");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=0.5",
        ])
        .args(["-metadata", &format!("album={album}")])
        .args(["-metadata", &format!("artist={artist}")])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::read(path).unwrap()
}

#[tokio::test]
async fn an_audiobook_is_checked_by_its_tags_and_brought_home_by_its_files_names() {
    let r = rig().await;
    let scratch = tempfile::tempdir().unwrap();
    let right = mp3(scratch.path(), "Dune", "Frank Herbert");
    let files = r.seed(&[
        ("Dune/CD1/Dune 01.mp3", right.clone()),
        ("Dune/CD1/Dune 02.mp3", right.clone()),
        ("Dune/cover.jpg", b"jpg".to_vec()),
    ]);
    let id = r.book_download("audiobook", &files).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        tree(&r.local.path().join("audiobooks/Frank Herbert/Dune")),
        ["Dune 01.mp3", "Dune 02.mp3"]
    );

    let r = rig().await;
    let wrong = mp3(scratch.path(), "Dune Messiah", "Frank Herbert");
    let files = r.seed(&[("Dune/01.mp3", wrong)]);
    let id = r.book_download("audiobook", &files).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    assert_eq!(
        r.held(id).await.as_deref(),
        Some("it says it's \"Dune Messiah\" by Frank Herbert")
    );
    assert_eq!(tree(&r.local.path().join("audiobooks")), [".keep"]);
}
