//! Scanning a books or comics library: each EPUB, PDF or comic archive, and each folder of
//! images in a comics library, is an edition, named by its path (`Author/Title/`,
//! `Author/Series/01 Title/`, `Series/Volume 01.cbz`, `Series/Chapter 012/`). Editions are
//! grouped into works, shared across libraries, so an ebook and its audiobook can be one work.
//! Files are read again only when new, changed, or read by an older reader. Nothing on disk is
//! ever written.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::SystemTime;

use anyhow::Context;
use sqlx::{SqliteConnection, SqlitePool};

use super::scan::{FoundFile, Media, ScanReport, has_extension, unix_seconds};
use super::{Library, LibraryKind};
use crate::books::naming::{self, Number};
use crate::search_keys::fold;

/// Ebooks a books library adopts.
pub(crate) const BOOK_EXTENSIONS: &[&str] = &["epub", "pdf", "mobi", "azw3", "azw"];
/// Comics a comics library adopts, besides folders of images.
pub(crate) const COMIC_EXTENSIONS: &[&str] = &["cbz", "cbr", "cb7", "pdf"];
/// Images that are a comic's pages.
pub(crate) const PAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "jxl"];
/// Which reading of files rows have: raised when the reader learns something, so files read
/// before are read again.
const READ_VERSION: i64 = 1;
/// Fewest images that make a folder a comic.
const FEWEST_PAGES: usize = 2;

/// One edition found by the walk.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    rel_path: String,
    format: Format,
    size: i64,
    modified: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Epub,
    Pdf,
    Cbz,
    Cbr,
    Cb7,
    Images,
    Mobi,
    Azw3,
}

impl Format {
    fn as_str(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Cbz => "cbz",
            Self::Cbr => "cbr",
            Self::Cb7 => "cb7",
            Self::Images => "images",
            Self::Mobi => "mobi",
            Self::Azw3 => "azw3",
        }
    }

    fn of(name: &str) -> Option<Self> {
        let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match extension.as_str() {
            "epub" => Self::Epub,
            "pdf" => Self::Pdf,
            "cbz" => Self::Cbz,
            "cbr" => Self::Cbr,
            "cb7" => Self::Cb7,
            "mobi" => Self::Mobi,
            "azw3" | "azw" => Self::Azw3,
            _ => return None,
        })
    }

    /// Why a file of this format isn't read, for the ones that aren't.
    fn not_read(self) -> Option<&'static str> {
        match self {
            Self::Mobi | Self::Azw3 => {
                Some("MOBI and AZW3 books aren't read; converted to EPUB, it would be")
            }
            Self::Cbr => Some("CBR (RAR) comics aren't read yet; converted to CBZ, it would be"),
            Self::Cb7 => Some("CB7 (7-Zip) comics aren't read yet; converted to CBZ, it would be"),
            _ => None,
        }
    }
}

/// What one edition says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
struct Read {
    title: String,
    authors: Vec<String>,
    series: Option<String>,
    number: Option<Number>,
    published: Option<String>,
    /// Why it isn't read.
    error: Option<String>,
}

/// Scans a books or comics library: walks it, reads the new and changed files, and saves it
/// all in one go.
///
/// # Errors
///
/// When the library's folder can't be walked or the database can't be written. A file that
/// can't be read isn't an error: it's saved with the reason, named from its path.
pub async fn scan(pool: &SqlitePool, library: &Library) -> anyhow::Result<ScanReport> {
    let progress = super::progress::Progress::start(pool, library.id, true).await;
    let scanned = scan_noting(pool, library, &progress).await;
    progress.finish().await;
    scanned
}

async fn scan_noting(
    pool: &SqlitePool,
    library: &Library,
    progress: &super::progress::Progress,
) -> anyhow::Result<ScanReport> {
    let (root, kind) = (library.path.clone(), library.kind);
    let media = if kind == LibraryKind::Comics {
        Media::Comics
    } else {
        Media::Books
    };
    let folders = progress.folders();
    let walk =
        tokio::task::spawn_blocking(move || super::walk::walk_from(&root, media, None, &folders));
    let walked = progress
        .walking(
            super::progress::TICK,
            super::health::unless_down(&library.path, walk),
        )
        .await??
        .with_context(|| format!("scanning {}", library.path.display()))?;
    let found = editions(walked.found);
    let known: HashMap<String, (i64, i64)> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT rel_path, size, modified_at FROM book_editions
         WHERE library_id = ? AND read_version >= ?",
    )
    .bind(library.id)
    .bind(READ_VERSION)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(path, size, modified)| (path, (size, modified)))
    .collect();
    let stale: Vec<&Found> = found
        .iter()
        .filter(|f| known.get(&f.rel_path) != Some(&(f.size, f.modified)))
        .collect();
    let read = stale
        .into_iter()
        .map(|found| {
            let read = read_one(kind, found);
            (found.rel_path.clone(), read)
        })
        .collect();
    store(
        pool,
        library,
        &found,
        read,
        (walked.skipped, &walked.ignored),
    )
    .await
}

/// The editions among the files a walk found: each book or comic file, and each folder holding
/// at least [`FEWEST_PAGES`] images and no book or comic file of its own.
fn editions(files: Vec<FoundFile>) -> Vec<Found> {
    let mut found = Vec::new();
    let mut folders: BTreeMap<String, (usize, i64, i64)> = BTreeMap::new();
    let mut holding_books: HashSet<String> = HashSet::new();
    for file in files {
        let folder = file
            .rel_path
            .rsplit_once('/')
            .map_or(String::new(), |(f, _)| f.to_owned());
        if has_extension(&file.rel_path, PAGE_EXTENSIONS) {
            let entry = folders.entry(folder).or_default();
            entry.0 += 1;
            entry.1 += file.size;
            entry.2 = entry.2.max(file.modified);
        } else if let Some(format) = Format::of(&file.rel_path) {
            holding_books.insert(folder);
            found.push(Found {
                rel_path: file.rel_path,
                format,
                size: file.size,
                modified: file.modified,
            });
        }
    }
    for (folder, (images, size, modified)) in folders {
        if !folder.is_empty() && images >= FEWEST_PAGES && !holding_books.contains(&folder) {
            found.push(Found {
                rel_path: folder,
                format: Format::Images,
                size,
                modified,
            });
        }
    }
    found.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    found
}

/// What one edition says: what its path says, and why it isn't read when its format isn't.
fn read_one(kind: LibraryKind, found: &Found) -> Read {
    let mut read = Read {
        error: found.format.not_read().map(str::to_owned),
        ..Read::default()
    };
    named_from_path(&mut read, kind, found);
    read
}

/// Fills in what the file didn't say from its path.
fn named_from_path(read: &mut Read, kind: LibraryKind, found: &Found) {
    if kind == LibraryKind::Comics {
        let name = naming::comic(&found.rel_path, found.format == Format::Images);
        read.series = read.series.take().or(name.series);
        read.number = read.number.take().or(name.number);
        if read.published.is_none() {
            read.published = name.year.map(|y| y.to_string());
        }
        if read.title.is_empty() {
            read.title = name.title;
        }
    } else {
        let name = naming::book(&found.rel_path);
        if read.series.is_none() {
            (read.series, read.number) = (name.series, name.number);
        }
        if read.title.is_empty() {
            read.title = name.title;
        }
        if read.authors.is_empty()
            && let Some(author) = name.author
        {
            read.authors.push(author);
        }
    }
}

/// Saves a scan in one transaction: editions read or seen, works, people, and the editions
/// gone missing.
async fn store(
    pool: &SqlitePool,
    library: &Library,
    found: &[Found],
    mut read: HashMap<String, Read>,
    (skipped, ignored): (usize, &[String]),
) -> anyhow::Result<ScanReport> {
    let now = unix_seconds(Some(SystemTime::now()));
    let mut tx = crate::db::write(pool).await?;
    let generation: i64 = sqlx::query_scalar(
        "UPDATE libraries SET scan_generation = scan_generation + 1, last_scan_at = ?
         WHERE id = ? RETURNING scan_generation",
    )
    .bind(now)
    .bind(library.id)
    .fetch_one(&mut *tx)
    .await?;
    let mut report = ScanReport {
        skipped,
        ..ScanReport::default()
    };
    for edition in found {
        report.files += 1;
        let first_seen = match read.remove(&edition.rel_path) {
            Some(one) => save(&mut tx, library, edition, &one, generation).await?,
            None => {
                sqlx::query(
                    "UPDATE book_editions SET seen_generation = ?, missing_since = NULL
                     WHERE library_id = ? AND rel_path = ?",
                )
                .bind(generation)
                .bind(library.id)
                .bind(&edition.rel_path)
                .execute(&mut *tx)
                .await?;
                continue;
            }
        };
        if first_seen == generation {
            report.added += 1;
        }
    }
    super::walk::keep_ignored(
        &mut tx,
        "book_editions",
        "rel_path",
        (library.id, generation),
        ignored,
    )
    .await?;
    report.newly_missing = sqlx::query(
        "UPDATE book_editions SET missing_since = ?
         WHERE library_id = ? AND seen_generation < ? AND missing_since IS NULL",
    )
    .bind(now)
    .bind(library.id)
    .bind(generation)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM book_editions
         WHERE library_id = ? AND missing_since IS NULL AND read_error IS NOT NULL",
    )
    .bind(library.id)
    .fetch_one(&mut *tx)
    .await?;
    report.unparsed = usize::try_from(unread)?;
    tx.commit().await?;
    Ok(report)
}

/// Saves one edition read in this scan with its work and authors; returns the generation it
/// was first seen in.
async fn save(
    tx: &mut SqliteConnection,
    library: &Library,
    edition: &Found,
    read: &Read,
    generation: i64,
) -> anyhow::Result<i64> {
    let work = save_work(tx, library, edition, read).await?;
    let (id, first_seen): (i64, i64) = sqlx::query_as(
        "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, read_error, work_id, title,
             published)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (library_id, rel_path) DO UPDATE SET
             format = excluded.format, size = excluded.size, modified_at = excluded.modified_at,
             seen_generation = excluded.seen_generation, missing_since = NULL,
             read_version = excluded.read_version, read_error = excluded.read_error,
             work_id = excluded.work_id, title = excluded.title, published = excluded.published
         RETURNING id, first_seen_generation",
    )
    .bind(library.id)
    .bind(&edition.rel_path)
    .bind(edition.format.as_str())
    .bind(edition.size)
    .bind(edition.modified)
    .bind(generation)
    .bind(generation)
    .bind(READ_VERSION)
    .bind(&read.error)
    .bind(work)
    .bind(&read.title)
    .bind(&read.published)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM book_credits WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (position, name) in read.authors.iter().enumerate() {
        let key = fold(name);
        if key.is_empty() {
            continue;
        }
        let person: i64 = sqlx::query_scalar(
            "INSERT INTO book_people (key, name) VALUES (?, ?)
             ON CONFLICT (key) DO UPDATE SET name = book_people.name RETURNING id",
        )
        .bind(&key)
        .bind(name)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT OR IGNORE INTO book_credits (edition_id, person_id, role, position)
             VALUES (?, ?, 'author', ?)",
        )
        .bind(id)
        .bind(person)
        .bind(i64::try_from(position)?)
        .execute(&mut *tx)
        .await?;
    }
    Ok(first_seen)
}

/// The work an edition holds, made or found by its key; returns its id. A work keeps the title
/// it was first given, and the series any of its editions names, as an edition named only by
/// its path (a PDF) knows less than one with metadata (its EPUB).
async fn save_work(
    tx: &mut SqliteConnection,
    library: &Library,
    edition: &Found,
    read: &Read,
) -> anyhow::Result<i64> {
    let series = match read.series.as_deref().filter(|s| !fold(s).is_empty()) {
        Some(name) => Some(
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO book_series (key, name) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET name = book_series.name RETURNING id",
            )
            .bind(fold(name))
            .bind(name)
            .fetch_one(&mut *tx)
            .await?,
        ),
        None => None,
    };
    let author = read
        .authors
        .first()
        .map(|name| fold(name))
        .filter(|a| !a.is_empty());
    let title = fold(&read.title);
    let key = match (&read.series, &read.number, &author) {
        (Some(series), Some(number), _) if library.kind == LibraryKind::Comics => {
            format!("series:{}\u{1f}{}", fold(series), number.text)
        }
        (_, _, Some(author)) if library.kind != LibraryKind::Comics && !title.is_empty() => {
            format!("name:{author}\u{1f}{title}")
        }
        _ => format!("file:{}:{}", library.id, edition.rel_path),
    };
    let id = sqlx::query_scalar(
        "INSERT INTO book_works (key, title, series_id, series_number, series_order)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (key) DO UPDATE SET
             series_id = coalesce(excluded.series_id, book_works.series_id),
             series_number = iif(excluded.series_id IS NULL, book_works.series_number,
                 excluded.series_number),
             series_order = iif(excluded.series_id IS NULL, book_works.series_order,
                 excluded.series_order)
         RETURNING id",
    )
    .bind(&key)
    .bind(&read.title)
    .bind(series)
    .bind(series.and(read.number.as_ref()).map(|n| n.text.clone()))
    .bind(series.and(read.number.as_ref()).map(|n| n.value))
    .fetch_one(&mut *tx)
    .await?;
    Ok(id)
}

#[cfg(test)]
mod tests;
