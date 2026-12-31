//! What the libraries hold and what's wanted of books, audiobooks and comics, read to be put
//! together as titles.

use std::collections::{BTreeSet, HashMap};

use super::super::FILES;
use super::{Stands, Title};
use crate::api::errors::ApiError;

/// A file present, with the title it's of.
#[derive(sqlx::FromRow)]
struct HeldFile {
    edition: i64,
    title_id: String,
    kind: String,
    title: String,
    library: String,
    size: i64,
    found: i64,
    volume: Option<f64>,
    bad: bool,
    /// Whether its cover can stand for the title.
    drawn: bool,
    author: Option<String>,
    work_id: i64,
    /// Its series' key, for a comic that has one.
    series_key: Option<String>,
}

/// Everything held, by title in the order given, and which title each work and comic series is.
#[derive(Default)]
pub(super) struct Shelf {
    pub(super) titles: Vec<Title>,
    /// A book's or audiobook's title, by its kind and work.
    pub(super) works: HashMap<(String, i64), usize>,
    /// A comic series' title, by its key.
    pub(super) series: HashMap<String, usize>,
}

/// What the libraries hold, as titles.
pub(super) async fn held(conn: &mut sqlx::SqliteConnection) -> Result<Shelf, ApiError> {
    let files: Vec<HeldFile> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT f.edition, replace(replace(replace(replace(f.id, 'books:w', 'b'),
                 'audiob', 'a'), 'comics:s', 's'), 'comics:w', 'c') AS title_id,
             f.kind, f.title, f.library, f.size, f.first_seen_generation AS found,
             iif(f.chapter, NULL, f.series_order) AS volume, f.problem IS NOT NULL AS bad,
             f.cover IS NOT NULL AND f.problem IS NULL
                 AND f.format IN ('epub', 'pdf', 'cbz', 'images') AS drawn,
             (SELECT p.name FROM book_credits c JOIN book_people p ON p.id = c.person_id
              WHERE c.edition_id = f.edition AND c.role = 'author' ORDER BY c.position LIMIT 1)
                 AS author,
             e.work_id, iif(f.kind IN ('comic', 'manga'), s.key, NULL) AS series_key
         FROM files f JOIN book_editions e ON e.id = f.edition
         JOIN book_works w ON w.id = e.work_id LEFT JOIN book_series s ON s.id = w.series_id
         ORDER BY f.chapter, f.series_order IS NULL, f.series_order, f.rel_path"
    )))
    .fetch_all(conn)
    .await?;
    let mut shelf = Shelf::default();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut volumes: HashMap<usize, Vec<f64>> = HashMap::new();
    for file in files {
        let index = *at.entry(file.title_id.clone()).or_insert_with(|| {
            shelf.titles.push(Title {
                id: file.title_id.clone(),
                kind: file.kind.clone(),
                title: file.title.clone(),
                author: None,
                state: Stands::InLibrary,
                monitored: None,
                wanted_book_id: None,
                wanted_comic_id: None,
                files: 0,
                size: 0,
                problems: 0,
                volumes: 0,
                missing: None,
                cover: None,
                wanted_cover: false,
                libraries: BTreeSet::new(),
                newest: 0,
                lacks: Vec::new(),
            });
            shelf.titles.len() - 1
        });
        let title = &mut shelf.titles[index];
        title.files += 1;
        title.size += file.size;
        title.problems += usize::from(file.bad);
        title.newest = title.newest.max(file.found);
        title.author = title.author.take().or(file.author);
        title.cover = title.cover.or(file.drawn.then_some(file.edition));
        title.libraries.insert(file.library);
        if let Some(volume) = file.volume.filter(|_| file.series_key.is_some()) {
            let here = volumes.entry(index).or_default();
            if !here.contains(&volume) {
                here.push(volume);
            }
        }
        match file.series_key {
            Some(key) => shelf.series.insert(key, index),
            None => shelf.works.insert((file.kind, file.work_id), index),
        };
    }
    for (index, here) in volumes {
        shelf.titles[index].volumes = here.len();
    }
    Ok(shelf)
}

/// A wanted book, audiobook or comic, as it's listed.
#[derive(sqlx::FromRow)]
pub(super) struct WantedRow {
    pub(super) id: i64,
    pub(super) kind: String,
    pub(super) title: String,
    pub(super) author: Option<String>,
    pub(super) monitored: bool,
    pub(super) library: Option<String>,
    pub(super) taken: bool,
    pub(super) cover: bool,
    /// A comic's series key.
    pub(super) key: String,
    /// A book's works in a library of its kind, as a JSON array.
    pub(super) works: String,
}

/// Every wanted book and audiobook, then every wanted comic.
pub(super) async fn wanted(conn: &mut sqlx::SqliteConnection) -> Result<Vec<WantedRow>, ApiError> {
    let taken = |column: &str| {
        format!(
            "EXISTS (SELECT 1 FROM downloads d WHERE d.{column} = w.id
                 AND d.state IN ('downloading', 'completed', 'transferring')) AS taken"
        )
    };
    let mut rows: Vec<WantedRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT w.id, w.kind, w.title, w.author, w.monitored, l.name AS library, {},
             EXISTS (SELECT 1 FROM open_library_works o
                 WHERE o.id = w.ol_work_id AND o.cover_id IS NOT NULL) AS cover, w.key,
             (SELECT json_group_array(id) FROM book_works WHERE id IN
                  (SELECT e.work_id FROM book_editions e JOIN libraries m ON m.id = e.library_id
                   WHERE e.missing_since IS NULL
                       AND m.kind = iif(w.kind = 'book', 'books', 'audiobooks')
                       AND (e.work_id IN (SELECT id FROM book_works WHERE key = w.key)
                           OR e.isbn IN (SELECT isbn FROM wanted_book_isbns
                                         WHERE wanted_book_id = w.id)))) AS works
         FROM wanted_books w LEFT JOIN libraries l ON l.id = w.library_id ORDER BY w.id",
        taken("wanted_book_id")
    )))
    .fetch_all(&mut *conn)
    .await?;
    let comics: Vec<WantedRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT w.id, iif(w.manga, 'manga', 'comic') AS kind, w.title, NULL AS author,
             w.monitored, l.name AS library, {}, 0 AS cover, w.key, '[]' AS works
         FROM wanted_comics w LEFT JOIN libraries l ON l.id = w.library_id ORDER BY w.id",
        taken("wanted_comic_id")
    )))
    .fetch_all(conn)
    .await?;
    rows.extend(comics);
    Ok(rows)
}
