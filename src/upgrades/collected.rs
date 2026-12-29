//! Moving a comic's chapters to the trash once a volume here holds them, for the series an admin
//! turned that on for. Only a chapter Melete downloaded for the series is moved, only while it's
//! still the very file it placed, and only when a volume in the same library, there as it was
//! scanned, has the chapter by its own pages' names, with at least three quarters as many pages
//! of it (a preview of the next chapter doesn't count). A chapter someone is partway through or
//! has bookmarks in, and one put back from the trash before, are left. As any replaced file, it can be put back for 30
//! days.

use super::wrong_volumes::{Stamp, Successor, set_aside_one};
use super::*;
use crate::book_release::{Collected, collected};

/// How long a place someone stopped at keeps a chapter where it is, in milliseconds.
pub(super) const READING_MS: i64 = 30 * 24 * 3600 * 1000;

/// A chapter Melete placed, of a series whose collected chapters go to the trash.
#[derive(sqlx::FromRow)]
struct Chapter {
    /// The series' key, and the chapter's number in it.
    key: String,
    number: f64,
    pages: i64,
    library_id: i64,
    root: String,
    rel_path: String,
    download_id: i64,
    #[sqlx(flatten)]
    stamp: Stamp,
}

/// Moves each chapter a volume here holds to its library's trash; how many went.
pub async fn trash_collected(pool: &SqlitePool) -> anyhow::Result<usize> {
    let chapters: Vec<Chapter> = sqlx::query_as(
        "SELECT w.key, k.series_order AS number, e.pages, e.library_id, l.path AS root,
             e.rel_path, p.download_id, p.size, p.modified_ns, p.inode, p.device
         FROM wanted_comics w
         JOIN book_series s ON s.key = w.key
         JOIN book_works k ON k.series_id = s.id AND k.chapter
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL AND e.pages > 0
         JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
         JOIN placed_files p ON p.path = rtrim(l.path, '/') || '/' || e.rel_path
         JOIN downloads d ON d.id = p.download_id AND d.wanted_comic_id = w.id
             AND d.state = 'imported'
         WHERE w.trash_collected = 1
           AND NOT EXISTS (SELECT 1 FROM trashed_files t WHERE t.library_id = e.library_id
               AND t.rel_path = e.rel_path AND t.restored_at IS NOT NULL)
           AND NOT EXISTS (SELECT 1 FROM book_progress g WHERE g.edition_id = e.id
               AND g.total_progression < 0.98 AND g.updated_at > ?)
           AND NOT EXISTS (SELECT 1 FROM book_marks m WHERE m.edition_id = e.id
               AND m.deleted_at IS NULL)
         ORDER BY w.key, k.series_order, p.download_id DESC",
    )
    .bind(unix_now().saturating_mul(1000) - READING_MS)
    .fetch_all(pool)
    .await?;
    let mut held: Option<(String, Vec<Collected>)> = None;
    let mut moved = 0;
    for chapter in chapters {
        if held.as_ref().is_none_or(|(key, _)| *key != chapter.key) {
            held = Some((chapter.key.clone(), collected(pool, &chapter.key).await?));
        }
        let volumes = held.as_ref().map_or(&[][..], |(_, held)| held.as_slice());
        let Some(successor) = volume_with(pool, volumes, &chapter).await? else {
            continue;
        };
        let _one_at_a_time = TRASH_LOCK.lock().await;
        let root = PathBuf::from(&chapter.root);
        let (rel, volume) = (chapter.rel_path, successor.rel.clone());
        let done = set_aside_one(
            pool,
            chapter.download_id,
            (chapter.library_id, &root),
            &rel,
            chapter.stamp.into(),
            Some(successor),
        );
        match done.await? {
            Ok(_) => {
                moved += 1;
                tracing::info!(chapter = rel, volume, "moved a chapter its volume holds");
            }
            Err(why) => tracing::debug!(chapter = rel, why, "a chapter its volume holds stays"),
        }
    }
    Ok(moved)
}

/// A volume's file in the chapter's library that holds the chapter, as it was scanned.
async fn volume_with(
    pool: &SqlitePool,
    volumes: &[Collected],
    chapter: &Chapter,
) -> sqlx::Result<Option<Successor>> {
    let Some(volume) = volumes.iter().find(|v| {
        v.library_id == chapter.library_id
            && v.number == chapter.number
            && v.pages * 4 >= chapter.pages * 3
    }) else {
        return Ok(None);
    };
    // A folder of images has no one file to find there.
    let row: Option<(String, i64, i64)> = sqlx::query_as(
        "SELECT rel_path, size, modified_at FROM book_editions
         WHERE id = ? AND missing_since IS NULL AND format <> 'images'",
    )
    .bind(volume.edition_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(rel, size, modified)| Successor {
        rel,
        size,
        modified,
    }))
}

#[cfg(test)]
mod tests;
