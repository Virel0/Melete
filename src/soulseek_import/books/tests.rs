use super::*;
use crate::slskd::Wanted;
use crate::soulseek_downloads::Part;

struct Rig {
    pool: SqlitePool,
    /// slskd's downloads folder.
    downloads: tempfile::TempDir,
    /// The libraries' parent: books/.
    local: tempfile::TempDir,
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

/// A books library, Dune wanted in it, and finished Soulseek download 4 of `files` (name,
/// bytes), written into slskd's folder as slskd would.
async fn rig(files: &[(&str, Vec<u8>)]) -> Rig {
    let downloads = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let books = local.path().join("books");
    std::fs::create_dir_all(&books).unwrap();
    std::fs::write(books.join(".keep"), b"").unwrap();
    let folder = "@@b\\Frank Herbert";
    let dir = own_folder(downloads.path(), 4).join("1");
    std::fs::create_dir_all(&dir).unwrap();
    let mut wanted = Vec::new();
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).unwrap();
        wanted.push(Wanted {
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
            files: wanted,
        }],
    };
    let pool = crate::db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO libraries (id, name, kind, path) VALUES (4, 'books', 'books', ?);
         INSERT INTO wanted_books (id, kind, title, author, key, language, library_id, monitored,
             added_at)
             VALUES (4, 'book', 'Dune', 'Frank Herbert', 'name:dune', 'en', 4, 1, 0);
         INSERT INTO downloads (id, source, soulseek, title, wanted_book_id, decision, state,
             added_at, updated_at, completed_at)
             VALUES (4, 'soulseek', ?, 'Frank Herbert - Dune.epub', 4, '{}', 'completed', 0, 0,
                 1);",
    )
    .bind(books.to_string_lossy().into_owned())
    .bind(serde_json::to_string(&stored).unwrap())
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

    fn books(&self) -> PathBuf {
        self.local.path().join("books")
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
async fn a_soulseek_ebook_that_fits_comes_home_named_for_the_book() {
    let book = epub("Dune", "Frank Herbert");
    let r = rig(&[("Frank Herbert - Dune.epub", book.clone())]).await;
    assert_eq!(next_due(&r.pool).await.unwrap(), Some(4));
    r.import().await;
    let dir = r.books().join("Frank Herbert/Dune");
    let (state, held, destination) = r.state().await;
    assert_eq!((state.as_str(), held), ("imported", None));
    assert_eq!(destination.as_deref(), Some(dir.to_str().unwrap()));
    assert_eq!(tree(&dir), ["Dune.epub"]);
    assert_eq!(std::fs::read(dir.join("Dune.epub")).unwrap(), book);
    assert!(!r.slskd_folder().exists(), "its own folder in slskd's goes");
}

#[tokio::test]
async fn a_soulseek_book_placed_is_known_for_the_very_file_placed() {
    let r = rig(&[("Frank Herbert - Dune.epub", epub("Dune", "Frank Herbert"))]).await;
    r.import().await;
    let placed = r.books().join("Frank Herbert/Dune/Dune.epub");
    // Recorded with its identity, as a torrent's files are, so "Wrong book" can tell it's the
    // file this download put there.
    assert_eq!(
        crate::transfer::placed_by(&r.pool, &placed).await.unwrap(),
        Some(4)
    );
}

#[tokio::test]
async fn a_soulseek_ebook_saying_its_another_is_held_and_leaves_nothing() {
    let r = rig(&[("Dune.epub", epub("Dune Messiah", "Frank Herbert"))]).await;
    r.import().await;
    let (state, held, destination) = r.state().await;
    assert_eq!(state, "completed");
    assert_eq!(destination, None);
    assert_eq!(
        held.as_deref(),
        Some("it says it's \"Dune Messiah\" by Frank Herbert")
    );
    assert_eq!(tree(&r.books()), [".keep"], "no part file or folder left");
    assert!(
        r.slskd_folder().join("1/Dune.epub").exists(),
        "kept for an admin"
    );
    assert_eq!(next_due(&r.pool).await.unwrap(), None, "a held one waits");

    // What the "Import anyway" route does.
    sqlx::query("UPDATE downloads SET held = NULL, import_anyway = 1 WHERE id = 4")
        .execute(&r.pool)
        .await
        .unwrap();
    r.import().await;
    assert_eq!(r.state().await.0, "imported");
    assert_eq!(tree(&r.books()), [".keep", "Frank Herbert/Dune/Dune.epub"]);
}

#[tokio::test]
async fn a_soulseek_book_in_no_format_taken_fails() {
    let r = rig(&[("Dune.mobi", b"mobi".to_vec())]).await;
    r.import().await;
    let message: String = sqlx::query_scalar("SELECT message FROM downloads WHERE id = 4")
        .fetch_one(&r.pool)
        .await
        .unwrap();
    assert_eq!(r.state().await.0, "failed");
    assert!(
        message.contains("it holds no book file in a format taken (EPUB, PDF)"),
        "{message}"
    );
    assert_eq!(tree(&r.books()), [".keep"]);
}
