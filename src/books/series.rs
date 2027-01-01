//! Which series the library's books are in, for those whose own file and folders name none, so a
//! trilogy is together without anyone tagging it. Two sources, in this order:
//!
//! - Open Library, on only with `MELETE_OPEN_LIBRARY_SERIES` (and Open Library itself): each such
//!   book's ISBN, title and author are asked about once, a few a run ([`LOOKUPS`], [`GAP`] apart),
//!   and what it says is kept. A book it has no series for is asked about again after
//!   [`NONE_FOR`]; one whose title or author changes, at once. Turned off, nothing more is asked
//!   and what was found stays.
//! - The titles themselves ([`titles`]), which nothing leaves the server for.
//!
//! What a file or folder names always wins and is never changed. The rest is worked out again
//! after each scan and each run ([`regroup`]), so it follows books that come, go or are renamed.
//! Only the database is written, never a file. Comics have a series of their own by their files.

use std::collections::HashMap;
use std::time::Duration;

use sqlx::{SqliteConnection, SqlitePool};

use crate::books::naming::Number;
use crate::open_library::{Client, InSeries};
use crate::search_keys::fold;

mod titles;

use titles::{Book, Place};

/// Books one run asks about at most.
pub const LOOKUPS: i64 = 60;
/// The time between two books of a run.
pub const GAP: Duration = Duration::from_secs(3);
/// How long Open Library having no series for a book is believed without asking again.
pub const NONE_FOR: i64 = 90 * 24 * 3600;
/// How often a run is made.
const EVERY: Duration = Duration::from_secs(3600);
/// How long after the server starts the first run waits.
const HOLD: Duration = Duration::from_secs(4 * 60);

/// SQL: works `w` with a book or audiobook in a library, and no comic.
const BOOKS: &str = "EXISTS (SELECT 1 FROM book_editions e JOIN libraries b ON b.id = e.library_id
         WHERE e.work_id = w.id AND e.missing_since IS NULL AND b.kind IN ('books', 'audiobooks'))
     AND NOT EXISTS (SELECT 1 FROM book_editions e JOIN libraries b ON b.id = e.library_id
         WHERE e.work_id = w.id AND b.kind = 'comics')";

/// SQL: work `w`'s first author, by an edition that's here when there's one.
const AUTHOR: &str = "(SELECT p.name FROM book_editions e
         JOIN book_credits c ON c.edition_id = e.id AND c.role = 'author'
         JOIN book_people p ON p.id = c.person_id
     WHERE e.work_id = w.id ORDER BY e.missing_since IS NOT NULL, e.id, c.position LIMIT 1)";

/// A work as [`regroup`] reads it.
#[derive(sqlx::FromRow)]
struct Work {
    id: i64,
    title: String,
    author: String,
    series: Option<String>,
    series_number: Option<String>,
    /// Where `series` comes from; None for its file or folders.
    series_from: Option<String>,
    /// What Open Library said.
    found: Option<String>,
    found_number: Option<String>,
}

impl Work {
    /// The series its own file or folders name.
    fn own(&self) -> Option<&str> {
        self.series
            .as_deref()
            .filter(|_| self.series_from.is_none())
    }
}

/// Works out again the series of every book whose own file and folders name none; returns how
/// many changed.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn regroup(pool: &SqlitePool) -> sqlx::Result<usize> {
    let works: Vec<Work> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT * FROM (
             SELECT w.id, w.title, coalesce({AUTHOR}, '') AS author, s.name AS series,
                 w.series_number, w.series_from, l.series AS found, l.number AS found_number
             FROM book_works w
             LEFT JOIN book_series s ON s.id = w.series_id
             LEFT JOIN book_series_lookups l ON l.work_id = w.id
             WHERE {BOOKS}
         ) ORDER BY title COLLATE NOCASE, id"
    )))
    .fetch_all(pool)
    .await?;
    let names = names(&works);
    let as_named = |work: &Work, name: &str| {
        let key = (titles::author_key(&work.author), titles::plain(name));
        names.get(&key).cloned().unwrap_or_else(|| name.to_owned())
    };
    let known: Vec<Book> = works
        .iter()
        .map(|w| Book {
            id: w.id,
            title: w.title.clone(),
            author: w.author.clone(),
            series: w.own().or(w.found.as_deref()).map(|name| as_named(w, name)),
        })
        .collect();
    let mut by_title = titles::places(&known);
    let mut changes = Vec::new();
    for work in works.iter().filter(|w| w.own().is_none()) {
        let found = work.found.as_ref().map(|name| Place {
            series: as_named(work, name),
            number: work.found_number.as_deref().and_then(Number::parse),
        });
        let from = if found.is_some() {
            "open_library"
        } else {
            "titles"
        };
        let place = found.or_else(|| by_title.remove(&work.id));
        let same = match &place {
            Some(p) => {
                work.series.as_deref().map(fold) == Some(fold(&p.series))
                    && work.series_number.as_deref() == p.number.as_ref().map(|n| n.text.as_str())
                    && work.series_from.as_deref() == Some(from)
            }
            None => work.series.is_none(),
        };
        if !same {
            changes.push((work.id, place, from));
        }
    }
    if changes.is_empty() {
        return Ok(0);
    }
    let mut tx = crate::db::write(pool).await?;
    let mut changed = 0;
    for (work, place, from) in changes {
        changed += put(&mut tx, work, place.as_ref(), from).await?;
    }
    tx.commit().await?;
    Ok(changed)
}

/// The one name each series goes by, by author and plain name ("The Mistborn Trilogy" is
/// "Mistborn"): as the author's own files write it, when they do, else as Open Library first does.
fn names(works: &[Work]) -> HashMap<(String, String), String> {
    let own = works.iter().filter_map(|w| Some((w, w.own()?)));
    let placed = works.iter().filter(|w| w.own().is_none());
    let found = placed.filter_map(|w| Some((w, w.found.as_deref()?)));
    let mut names = HashMap::new();
    for (work, name) in own.chain(found) {
        names
            .entry((titles::author_key(&work.author), titles::plain(name)))
            .or_insert_with(|| name.to_owned());
    }
    names
}

/// Puts a work in a series, or in none, unless its file has named one since; 1 when it did.
async fn put(
    tx: &mut SqliteConnection,
    work: i64,
    place: Option<&Place>,
    from: &str,
) -> sqlx::Result<usize> {
    let series: Option<i64> = match place {
        Some(place) => Some(
            sqlx::query_scalar(
                "INSERT INTO book_series (key, name) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET name = book_series.name RETURNING id",
            )
            .bind(fold(&place.series))
            .bind(&place.series)
            .fetch_one(&mut *tx)
            .await?,
        ),
        None => None,
    };
    let number = place.and_then(|p| p.number.as_ref());
    let put = sqlx::query(
        "UPDATE book_works SET series_id = ?, series_number = ?, series_order = ?, series_from = ?
         WHERE id = ? AND (series_id IS NULL OR series_from IS NOT NULL)",
    )
    .bind(series)
    .bind(number.map(|n| n.text.as_str()))
    .bind(number.map(|n| n.value))
    .bind(series.map(|_| from))
    .bind(work)
    .execute(tx)
    .await?;
    Ok(usize::try_from(put.rows_affected()).unwrap_or(usize::MAX))
}

/// What a run of lookups did.
#[derive(Debug, Default, PartialEq)]
pub struct Looked {
    /// Books asked about, whatever was found.
    pub looked_up: usize,
    /// Of those, the ones Open Library has in a series.
    pub found: usize,
    /// Of those, the ones that couldn't be asked about, kept nowhere so a later run asks again.
    pub failed: usize,
}

/// Asks Open Library, with the setting on, about books in no series by their own file or folders:
/// never asked about first, then the longest ago; `gap` between two. Stops after three failures
/// in a row: the service is down.
///
/// # Errors
///
/// When the database can't be read or written.
pub async fn look_up(
    pool: &SqlitePool,
    client: &Client,
    now: i64,
    gap: Duration,
) -> anyhow::Result<Looked> {
    let mut looked = Looked::default();
    if !crate::settings::open_library_series(pool).await? {
        return Ok(looked);
    }
    let due: Vec<(i64, String, String, Option<String>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT b.id, b.title, b.author, b.isbn FROM (
                 SELECT w.id, w.title, {AUTHOR} AS author,
                     (SELECT e.isbn FROM book_editions e WHERE e.work_id = w.id
                          AND e.isbn IS NOT NULL AND e.missing_since IS NULL
                      ORDER BY e.id LIMIT 1) AS isbn
                 FROM book_works w
                 WHERE (w.series_id IS NULL OR w.series_from IS NOT NULL) AND {BOOKS}
             ) b LEFT JOIN book_series_lookups l ON l.work_id = b.id
             WHERE trim(b.title) <> '' AND trim(b.author) <> ''
                 AND (l.work_id IS NULL OR l.title <> b.title OR l.author <> b.author
                     OR (l.series IS NULL AND l.fetched_at < ?))
             ORDER BY l.work_id IS NOT NULL, l.fetched_at, b.id LIMIT ?"
        )))
        .bind(now - NONE_FOR)
        .bind(LOOKUPS)
        .fetch_all(pool)
        .await?;
    let mut failing = 0;
    for (work, title, author, isbn) in due {
        if looked.looked_up > 0 {
            tokio::time::sleep(gap).await;
        }
        looked.looked_up += 1;
        match client
            .series_of(titles::asked_as(&title), &author, isbn.as_deref())
            .await
        {
            Ok(found) => {
                failing = 0;
                keep(pool, (work, &title, &author), found.as_ref(), now).await?;
                looked.found += usize::from(found.is_some());
            }
            Err(err) => {
                looked.failed += 1;
                failing += 1;
                tracing::warn!(
                    error = format!("{err:#}"),
                    "couldn't look up a book's series"
                );
                if failing == 3 {
                    break;
                }
            }
        }
    }
    Ok(looked)
}

/// Keeps what Open Library said about a work asked for as `title` by `author`.
async fn keep(
    pool: &SqlitePool,
    (work, title, author): (i64, &str, &str),
    found: Option<&InSeries>,
    now: i64,
) -> sqlx::Result<()> {
    // A work gone meanwhile has nothing to keep it for.
    sqlx::query(
        "INSERT INTO book_series_lookups (work_id, title, author, series, number, fetched_at)
         SELECT id, ?2, ?3, ?4, ?5, ?6 FROM book_works WHERE id = ?1
         ON CONFLICT (work_id) DO UPDATE SET title = excluded.title, author = excluded.author,
             series = excluded.series, number = excluded.number,
             fetched_at = excluded.fetched_at",
    )
    .bind(work)
    .bind(title)
    .bind(author)
    .bind(found.map(|f| f.name.as_str()))
    .bind(
        found
            .and_then(|f| f.number.as_ref())
            .map(|n| n.text.as_str()),
    )
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Works out books' series ([`look_up`], then [`regroup`]) once an hour and when an admin asks,
/// the first run a few minutes after the server starts.
pub async fn run(pool: SqlitePool) {
    crate::jobs::repeat_task_after(
        "book-series",
        HOLD,
        EVERY,
        &crate::jobs::BOOK_SERIES,
        || async {
            if let Some(client) = crate::open_library::shared() {
                match look_up(&pool, &client, crate::db::unix_now(), GAP).await {
                    Ok(looked) if looked == Looked::default() => {}
                    Ok(looked) => tracing::info!(
                        looked_up = looked.looked_up,
                        found = looked.found,
                        failed = looked.failed,
                        "looked up books' series"
                    ),
                    Err(err) => {
                        tracing::error!(
                            error = format!("{err:#}"),
                            "looking up books' series stopped"
                        );
                    }
                }
            }
            regroup_noting(&pool).await;
        },
    )
    .await;
}

/// [`regroup`], for whoever goes on whether or not it worked.
pub async fn regroup_noting(pool: &SqlitePool) {
    match regroup(pool).await {
        Ok(0) => {}
        Ok(changed) => tracing::info!(changed, "worked out books' series"),
        Err(err) => tracing::error!(error = %err, "couldn't work out books' series"),
    }
}

#[cfg(test)]
mod tests;
