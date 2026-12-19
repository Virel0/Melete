//! Which book file KOReader means. KOReader names a document by the MD5 of samples of its bytes
//! (its "partial MD5"), so Melete reads the same samples of each book file once, as the file
//! was then (its size and last change), and finds the edition a synced position is for. Only
//! files KOReader opens as they are (EPUB, PDF and CBZ) are named; a comic that's a folder of
//! images has no such name. The protocol is written here from its description; nothing of
//! KOReader's or its sync server's code is copied.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};
use sqlx::SqlitePool;

use crate::access::Access;

/// How many bytes each sample is, and how far apart they grow: one at the start, then at 1 KiB,
/// 4 KiB, 16 KiB and so on, each four times further, up to 1 GiB.
const SAMPLE: u64 = 1024;
const SAMPLES: u32 = 12;

/// Editions KOReader can be syncing: a book's EPUB or PDF, a comic's CBZ or PDF, readable, not
/// missing, not copy-protected. `e` is `book_editions`, `l` its library.
const NAMED: &str = "((l.kind = 'books' AND e.format IN ('epub', 'pdf'))
    OR (l.kind = 'comics' AND e.format IN ('cbz', 'pdf')))
    AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL";

/// The most files read in one go when a document isn't known yet.
const FILL_AT_MOST: i64 = 5_000;

/// The offset of sample `i`: the first at the start of the file (KOReader shifts 1 KiB by a
/// negative amount there, which comes to 0), then 1 KiB × 4^(i - 1).
fn sample_at(i: u32) -> u64 {
    if i == 0 { 0 } else { SAMPLE << (2 * (i - 1)) }
}

/// KOReader's partial MD5 of the file at `path`, as lowercase hex: the MD5 of up to 1 KiB at
/// each sample's offset, stopping at the first that's past the end. Blocking.
pub fn partial_md5(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut md5 = Md5::new();
    let mut sample = Vec::with_capacity(SAMPLE as usize);
    for i in 0..SAMPLES {
        file.seek(SeekFrom::Start(sample_at(i)))?;
        sample.clear();
        (&mut file).take(SAMPLE).read_to_end(&mut sample)?;
        if sample.is_empty() {
            break;
        }
        md5.update(&sample);
    }
    Ok(md5.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `document` looks like a KOReader document name: 32 hex digits.
pub fn is_document(document: &str) -> bool {
    document.len() == 32 && document.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The edition named `document` that someone with `access` may see, with its format, when
/// there's one; files not named yet are read first when it isn't known.
pub async fn edition_named(
    pool: &SqlitePool,
    access: &Access,
    document: &str,
) -> anyhow::Result<Option<(i64, String)>> {
    let document = document.to_ascii_lowercase();
    if let Some(found) = known(pool, access, &document).await? {
        return Ok(Some(found));
    }
    name_files(pool, access).await?;
    Ok(known(pool, access, &document).await?)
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

/// Reads KOReader's name for each file someone with `access` may see that hasn't one for the
/// file as it is now, skipping libraries that are down and files that can't be read.
async fn name_files(pool: &SqlitePool, access: &Access) -> anyhow::Result<()> {
    let unnamed: Vec<(i64, String, String, i64, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT e.id, l.path, e.rel_path, e.size, e.modified_at FROM book_editions e
             JOIN libraries l ON l.id = e.library_id
             LEFT JOIN koreader_documents d ON d.edition_id = e.id
             WHERE (d.edition_id IS NULL OR d.size != e.size OR d.modified_at != e.modified_at)
               AND {NAMED} AND {}
             LIMIT {FILL_AT_MOST}",
            access.edition_sql("e")
        )))
        .fetch_all(pool)
        .await?;
    let files: Vec<(i64, PathBuf, i64, i64)> = unnamed
        .into_iter()
        .filter(|(_, root, ..)| crate::library::health::down_at(Path::new(root)).is_none())
        .map(|(id, root, rel, size, modified)| (id, Path::new(&root).join(rel), size, modified))
        .collect();
    let named = tokio::task::spawn_blocking(move || {
        files
            .into_iter()
            .filter_map(|(id, path, size, modified)| {
                Some((id, partial_md5(&path).ok()?, size, modified))
            })
            .collect::<Vec<_>>()
    })
    .await?;
    for (id, document, size, modified) in named {
        sqlx::query(
            "INSERT INTO koreader_documents (edition_id, document, size, modified_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (edition_id) DO UPDATE SET document = excluded.document,
                 size = excluded.size, modified_at = excluded.modified_at",
        )
        .bind(id)
        .bind(document)
        .bind(size)
        .bind(modified)
        .execute(pool)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
