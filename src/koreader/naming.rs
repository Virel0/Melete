//! Finding the edition a KOReader document name is for. Names are read in the background, one
//! fill at a time: a document not known yet is answered as unknown at once and starts a fill,
//! so a sync never waits on reading files. A file that can't be read is noted, and not read
//! again until it changes; libraries that are down are left alone.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sqlx::SqlitePool;

use super::partial_md5;
use crate::access::Access;

/// Editions KOReader can be syncing: a book's EPUB or PDF, a comic's CBZ, CBR, CB7 or PDF, readable, not
/// missing, not copy-protected. `e` is `book_editions`, `l` its library.
const NAMED: &str = "((l.kind = 'books' AND e.format IN ('epub', 'pdf'))
    OR (l.kind = 'comics' AND e.format IN ('cbz', 'cbr', 'cb7', 'pdf')))
    AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL";

/// The most files read in one batch of a fill.
const FILL_AT_MOST: i64 = 5_000;

/// Whether a fill is under way, shared by the routes that may start one.
#[derive(Clone, Default)]
pub struct Naming {
    filling: Arc<AtomicBool>,
}

/// Lets the next fill start when the one it was made for ends, however it ends.
struct Filling(Arc<AtomicBool>);

impl Drop for Filling {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Naming {
    /// Starts naming the files not named yet, in the background, unless a fill is under way.
    pub fn start(&self, pool: &SqlitePool) {
        if self.filling.swap(true, Ordering::SeqCst) {
            return;
        }
        let (pool, done) = (pool.clone(), Filling(self.filling.clone()));
        tokio::spawn(async move {
            let _done = done;
            if let Err(err) = fill(&pool).await {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "could not name KOReader's documents"
                );
            }
        });
    }

    /// Whether a fill is under way.
    #[cfg(test)]
    pub fn filling(&self) -> bool {
        self.filling.load(Ordering::SeqCst)
    }
}

/// The edition named `document` that someone with `access` may see, with its format, when it's
/// known; when it isn't, a fill is started and the answer is none for now.
pub async fn edition_named(
    pool: &SqlitePool,
    naming: &Naming,
    access: &Access,
    document: &str,
) -> anyhow::Result<Option<(i64, String)>> {
    let document = document.to_ascii_lowercase();
    let found = known(pool, access, &document).await?;
    if found.is_none() {
        naming.start(pool);
    }
    Ok(found)
}

async fn known(
    pool: &SqlitePool,
    access: &Access,
    document: &str,
) -> sqlx::Result<Option<(i64, String)>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.format FROM koreader_documents d
         JOIN book_editions e ON e.id = d.edition_id
         JOIN libraries l ON l.id = e.library_id
         WHERE d.document = ? AND d.size = e.size AND d.modified_at = e.modified_at
           AND {NAMED} AND {}
         ORDER BY e.id LIMIT 1",
        access.edition_sql("e")
    )))
    .bind(document)
    .fetch_optional(pool)
    .await
}

/// Names every file not named for how it is now, a batch at a time, in libraries that answer,
/// until none is left or a batch names nothing.
pub async fn fill(pool: &SqlitePool) -> anyhow::Result<()> {
    while name_batch(pool).await? > 0 {}
    Ok(())
}

/// Reads KOReader's name for up to [`FILL_AT_MOST`] files that haven't one for the file as it is
/// now, in libraries that are up, noting those that can't be read; how many were noted either
/// way.
async fn name_batch(pool: &SqlitePool) -> anyhow::Result<usize> {
    let libraries: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, path FROM libraries WHERE kind IN ('books', 'comics')")
            .fetch_all(pool)
            .await?;
    let up: Vec<i64> = libraries
        .into_iter()
        .filter(|(_, root)| crate::library::health::down_at(Path::new(root)).is_none())
        .map(|(id, _)| id)
        .collect();
    let unnamed: Vec<(i64, String, String, i64, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT e.id, l.path, e.rel_path, e.size, e.modified_at FROM book_editions e
             JOIN libraries l ON l.id = e.library_id
             LEFT JOIN koreader_documents d ON d.edition_id = e.id
             WHERE (d.edition_id IS NULL OR d.size != e.size OR d.modified_at != e.modified_at)
               AND l.id IN (SELECT value FROM json_each(?)) AND {NAMED}
             ORDER BY e.id
             LIMIT {FILL_AT_MOST}"
        )))
        .bind(serde_json::to_string(&up)?)
        .fetch_all(pool)
        .await?;
    let mut noted = 0;
    for (id, root, rel_path, size, modified) in unnamed {
        let path: PathBuf = Path::new(&root).join(rel_path);
        let read = crate::library::health::within(
            Path::new(&root),
            crate::library::health::LIMIT,
            move || partial_md5(&path),
        )
        .await;
        // Its library stopped answering: left for a later fill, not noted against the file.
        let Ok(read) = read else {
            continue;
        };
        sqlx::query(
            "INSERT INTO koreader_documents (edition_id, document, size, modified_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (edition_id) DO UPDATE SET document = excluded.document,
                 size = excluded.size, modified_at = excluded.modified_at",
        )
        .bind(id)
        .bind(read.ok())
        .bind(size)
        .bind(modified)
        .execute(pool)
        .await?;
        noted += 1;
    }
    Ok(noted)
}
