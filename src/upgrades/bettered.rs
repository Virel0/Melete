//! Moving a book to the trash once a better one Melete looked for is in the library, while an
//! admin has upgrades of books on: an ebook by a copy in a better-ranked format with about as
//! much text, and a manga volume taken in black and white by a coloured one with at least three
//! quarters as many pages. Only a file Melete downloaded is moved, only while it's still the very
//! file it placed, and only when the better one was downloaded for the same wanted book or
//! comic, is in the same library as the same work, in the same language, there as it was
//! scanned, and can be read. Neither may be one an admin had brought home unchecked: what such a
//! file is can't be told. One someone is partway through or has highlights or bookmarks in, and
//! one put back from the trash before, are left. As any replaced file, it can be put back for 30
//! days. Where people were in it is carried over, as
//! far as the two can be compared.

use super::collected::READING_MS;
use super::wrong_volumes::{Stamp, Successor, set_aside_one};
use super::*;
use crate::book_release;

/// How far through a book it's counted as finished, as in the reading statistics.
const FINISHED: f64 = 0.95;
/// Words a page of a book has at least, and at most, on average: outside that, one of the two
/// copies isn't the whole book.
const PAGE_WORDS: (i64, i64) = (200, 1_000);

/// A file Melete placed, with another it placed since for the same wanted book or comic.
#[derive(sqlx::FromRow)]
struct Pair {
    id: i64,
    comic: bool,
    format: String,
    language: Option<String>,
    release: String,
    words: i64,
    pages: i64,
    library_id: i64,
    root: String,
    rel_path: String,
    download_id: i64,
    #[sqlx(flatten)]
    stamp: Stamp,
    better_id: i64,
    better_format: String,
    better_language: Option<String>,
    better_release: String,
    better_words: i64,
    better_pages: i64,
    better_rel: String,
    better_size: i64,
    better_modified: i64,
}

impl Pair {
    /// Whether the two are in one language, by what their files and releases' names say.
    fn one_language(&self) -> bool {
        let this = book_release::language_of(self.language.as_deref(), &self.release);
        let other =
            book_release::language_of(self.better_language.as_deref(), &self.better_release);
        this.is_some() && this == other
    }

    /// Whether the other copy is as whole as this one, by what the scan counted in both.
    fn as_whole(&self) -> bool {
        if self.comic {
            return self.pages > 0 && self.better_pages * 4 >= self.pages * 3;
        }
        let fits = |words: i64, pages: i64| {
            words > 0 && pages > 0 && {
                let (fewest, most) = PAGE_WORDS;
                words >= pages * fewest && words <= pages * most
            }
        };
        match (self.words > 0, self.better_words > 0) {
            (true, true) => self.better_words * 4 >= self.words * 3,
            (false, true) => fits(self.better_words, self.pages),
            (true, false) => fits(self.words, self.better_pages),
            (false, false) => false,
        }
    }
}

/// Moves each book a better one replaced to its library's trash; how many went.
pub async fn trash_bettered(pool: &SqlitePool) -> anyhow::Result<usize> {
    if !book_release::upgrades(pool).await? {
        return Ok(0);
    }
    let rules = book_release::rules(pool).await?;
    let mut moved = 0;
    let mut gone = Vec::new();
    for pair in pairs(pool).await? {
        let better = pair.comic
            || rules.place("book", &pair.better_format) > rules.place("book", &pair.format);
        if !better || !pair.as_whole() || !pair.one_language() || gone.contains(&pair.id) {
            continue;
        }
        let successor = Successor {
            rel: pair.better_rel.clone(),
            size: pair.better_size,
            modified: pair.better_modified,
        };
        let _one_at_a_time = TRASH_LOCK.lock().await;
        let root = PathBuf::from(&pair.root);
        let done = set_aside_one(
            pool,
            pair.download_id,
            (pair.library_id, &root),
            &pair.rel_path,
            pair.stamp.into(),
            Some(successor),
        );
        let (book, by) = (pair.rel_path.as_str(), pair.better_rel.as_str());
        match done.await? {
            Ok(_) => {
                moved += 1;
                gone.push(pair.id);
                carry_places(pool, pair.id, pair.better_id).await?;
                tracing::info!(book, by, "moved a book a better one replaced");
            }
            Err(why) => tracing::debug!(book, why, "a book a better one replaces stays"),
        }
    }
    Ok(moved)
}

/// Every file placed for a wanted book or comic with another placed for it as the same work in
/// the same library: for a comic, a black and white volume with a coloured one.
async fn pairs(pool: &SqlitePool) -> sqlx::Result<Vec<Pair>> {
    sqlx::query_as(
        "WITH placed AS (
             SELECT e.id, e.work_id, e.format, e.language, d.title AS release, e.library_id, l.path AS root, e.rel_path,
                 e.size AS scanned, e.modified_at, e.read_error, e.drm,
                 (SELECT coalesce(sum(words), 0) FROM book_chapters WHERE edition_id = e.id)
                     AS words,
                 (SELECT count(*) FROM book_pages WHERE edition_id = e.id) AS pages,
                 d.id AS download_id, d.wanted_book_id, d.wanted_comic_id,
                 coalesce(json_extract(d.decision, '$.fallback'), 0) AS fallback,
                 coalesce(json_extract(d.decision, '$.coloured'), 0) AS coloured,
                 p.size, p.modified_ns, p.inode, p.device
             FROM downloads d
             JOIN placed_files p ON p.download_id = d.id
             JOIN libraries l ON l.kind IN ('books', 'comics')
             JOIN book_editions e ON e.library_id = l.id AND e.missing_since IS NULL
                 AND p.path = rtrim(l.path, '/') || '/' || e.rel_path AND p.size = e.size
                 AND p.modified_ns / 1000000000 = e.modified_at
             JOIN book_works k ON k.id = e.work_id AND NOT k.chapter
             WHERE d.state = 'imported' AND d.import_anyway = 0
               AND (d.wanted_book_id IN (SELECT id FROM wanted_books WHERE kind = 'book')
                   OR d.wanted_comic_id IN
                       (SELECT id FROM wanted_comics WHERE colour = 'colour'))
         )
         SELECT o.id, o.wanted_comic_id IS NOT NULL AS comic, o.format, o.language, o.release, o.words, o.pages,
             o.library_id, o.root, o.rel_path, o.download_id, o.size, o.modified_ns, o.inode,
             o.device, n.id AS better_id, n.format AS better_format,
             n.language AS better_language, n.release AS better_release, n.words AS better_words,
             n.pages AS better_pages, n.rel_path AS better_rel, n.scanned AS better_size,
             n.modified_at AS better_modified
         FROM placed o
         JOIN placed n ON n.work_id = o.work_id AND n.library_id = o.library_id AND n.id <> o.id
             AND n.wanted_book_id IS o.wanted_book_id AND n.wanted_comic_id IS o.wanted_comic_id
             AND n.read_error IS NULL AND n.drm = 0
         WHERE (o.wanted_comic_id IS NULL
                 OR (o.fallback = 1 AND n.fallback = 0 AND n.coloured = 1))
           AND NOT EXISTS (SELECT 1 FROM trashed_files t WHERE t.library_id = o.library_id
               AND t.rel_path = o.rel_path AND t.restored_at IS NOT NULL)
           AND NOT EXISTS (SELECT 1 FROM book_progress g WHERE g.edition_id = o.id
               AND g.total_progression < ?1 AND g.updated_at > ?2)
           AND NOT EXISTS (SELECT 1 FROM book_marks m WHERE m.edition_id = o.id
               AND m.deleted_at IS NULL)
           AND NOT EXISTS (SELECT 1 FROM reading_history h WHERE h.edition_id = o.id
               AND h.progression < ?1 AND h.last_at > ?2
               AND NOT EXISTS (SELECT 1 FROM reading_history later
                   WHERE later.edition_id = h.edition_id AND later.user_id = h.user_id
                     AND later.last_at > h.last_at))
         ORDER BY o.id, n.id",
    )
    .bind(FINISHED)
    .bind(unix_now().saturating_mul(1000) - READING_MS)
    .fetch_all(pool)
    .await
}

/// Carries people's places in edition `from` over to `to`, where they have none there: the page
/// as far through one made of pages, and the end of a text for those who finished it. A place
/// partway through a text can't be told in another file, so it isn't guessed.
async fn carry_places(pool: &SqlitePool, from: i64, to: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             device, updated_at)
         SELECT g.user_id, ?2, printf('p%03d.jpg', CAST(round(g.total_progression * p.last) AS INTEGER)),
             0, g.total_progression, g.device, g.updated_at
         FROM book_progress g
         JOIN (SELECT max(number) AS last FROM book_pages WHERE edition_id = ?2) p
             ON p.last IS NOT NULL
         WHERE g.edition_id = ?1
         ON CONFLICT (user_id, edition_id) DO NOTHING",
    )
    .bind(from)
    .bind(to)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             device, updated_at)
         SELECT g.user_id, ?2, printf('chapters/c%03d.json', c.last), 1, 1, g.device, g.updated_at
         FROM book_progress g
         JOIN (SELECT max(number) AS last FROM book_chapters WHERE edition_id = ?2) c
             ON c.last IS NOT NULL
         WHERE g.edition_id = ?1 AND g.total_progression >= ?3
         ON CONFLICT (user_id, edition_id) DO NOTHING",
    )
    .bind(from)
    .bind(to)
    .bind(FINISHED)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
