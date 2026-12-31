//! Manage, Books, Library: every comic series, book and audiobook held or wanted, each with
//! where it stands (here, on its way, missing, or not looked for), and changing several wanted
//! ones at once. A wanted title a library has is one title with it.

use std::collections::{BTreeSet, HashMap};

use axum::extract::Path;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;

use super::*;
use crate::book_release;
use crate::book_search::{self, Target};
use crate::progress::{self, Progress};

/// Wanted titles changed at once at most.
const MOST_CHANGED: usize = 500;
/// Missing volumes named at most; `missing` counts them all.
const MOST_NAMED: usize = 500;

/// How a title stands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stands {
    /// All that's wanted of it is here, or it's here and not on the wanted list.
    InLibrary,
    /// A download for it is under way.
    Downloading,
    /// Looked for, and not all here.
    Missing,
    /// On the wanted list, not all here, and not looked for.
    Unmonitored,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Narrow {
    InLibrary,
    Downloading,
    Missing,
    Unmonitored,
    Wanted,
    Problems,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Books,
    Comics,
    Audiobooks,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Order {
    #[default]
    Title,
    Author,
    Newest,
    Size,
}

/// Unknown fields are refused, so a misspelt filter isn't everything.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Which {
    show: Option<Narrow>,
    kind: Option<Kind>,
    /// A library, by its name.
    library: Option<String>,
    /// Words in a title or an author's name.
    q: Option<String>,
    #[serde(default)]
    sort: Order,
    limit: Option<i64>,
    #[serde(default)]
    offset: usize,
}

/// A page of the titles held or wanted.
#[derive(Debug, Serialize)]
pub(super) struct Titles {
    /// How many match, whatever the page.
    total: usize,
    /// How many of the kind and library asked for there are of each.
    counts: Tally,
    items: Vec<Title>,
}

#[derive(Debug, Default, Serialize)]
struct Tally {
    all: usize,
    in_library: usize,
    downloading: usize,
    missing: usize,
    unmonitored: usize,
    wanted: usize,
    problems: usize,
}

/// A comic series, book or audiobook, held or wanted.
#[derive(Debug, Clone, Serialize)]
struct Title {
    /// Names it here: a series, a work of one kind, or a wanted one that isn't here.
    id: String,
    /// `book`, `comic`, `manga` or `audiobook`.
    kind: String,
    title: String,
    author: Option<String>,
    state: Stands,
    /// Whether it's looked for; None when it isn't on the wanted list.
    monitored: Option<bool>,
    wanted_book_id: Option<i64>,
    wanted_comic_id: Option<i64>,
    files: usize,
    size: i64,
    /// Files Melete can't open.
    problems: usize,
    /// A comic's volumes here, and how many wanted ones aren't; None when that isn't known.
    volumes: usize,
    missing: Option<usize>,
    /// An edition whose cover stands for it.
    cover: Option<i64>,
    /// Whether `/wanted/books/{id}/cover` has one.
    wanted_cover: bool,
    /// The libraries it's in, or goes to while it isn't here.
    libraries: BTreeSet<String>,
    /// When a scan first found its newest file; 0 while it isn't here.
    #[serde(skip)]
    newest: i64,
    /// The wanted volumes that aren't here.
    #[serde(skip)]
    lacks: Vec<f64>,
}

impl Title {
    /// Its name as a wanted title, by which a page opened before it arrived still finds it.
    fn wanted_name(&self) -> Option<String> {
        self.wanted_book_id
            .map(|id| format!("wb{id}"))
            .or(self.wanted_comic_id.map(|id| format!("wc{id}")))
    }

    fn is(&self, kind: Kind) -> bool {
        match kind {
            Kind::Books => self.kind == "book",
            Kind::Audiobooks => self.kind == "audiobook",
            Kind::Comics => self.kind == "comic" || self.kind == "manga",
        }
    }

    fn shown_for(&self, show: Narrow) -> bool {
        match show {
            Narrow::InLibrary => self.state == Stands::InLibrary,
            Narrow::Downloading => self.state == Stands::Downloading,
            Narrow::Missing => self.state == Stands::Missing,
            Narrow::Unmonitored => self.monitored == Some(false),
            Narrow::Wanted => self.monitored.is_some(),
            Narrow::Problems => self.problems > 0,
        }
    }
}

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
struct Shelf {
    titles: Vec<Title>,
    /// A book's or audiobook's title, by its kind and work.
    works: HashMap<(String, i64), usize>,
    /// A comic series' title, by its key.
    series: HashMap<String, usize>,
}

/// What the libraries hold, as titles.
async fn held(conn: &mut sqlx::SqliteConnection) -> Result<Shelf, ApiError> {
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
struct WantedRow {
    id: i64,
    kind: String,
    title: String,
    author: Option<String>,
    monitored: bool,
    library: Option<String>,
    taken: bool,
    cover: bool,
    /// A comic's series key.
    key: String,
    /// A book's works in a library of its kind, as a JSON array.
    works: String,
}

/// Every wanted book and audiobook, then every wanted comic.
async fn wanted(conn: &mut sqlx::SqliteConnection) -> Result<Vec<WantedRow>, ApiError> {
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
             (SELECT coalesce(json_group_array(id), '[]') FROM (SELECT DISTINCT k.id
                  FROM book_works k
                  JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
                  JOIN libraries m ON m.id = e.library_id
                      AND m.kind = iif(w.kind = 'book', 'books', 'audiobooks')
                  WHERE k.key = w.key OR e.isbn IN
                      (SELECT isbn FROM wanted_book_isbns WHERE wanted_book_id = w.id)
                  ORDER BY k.key != w.key, k.id)) AS works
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

/// Every title held or wanted.
async fn everything(pool: &SqlitePool) -> Result<Vec<Title>, ApiError> {
    let (mut shelf, rows) = {
        // One moment for both: a scan may be writing.
        let mut read = pool.begin().await?;
        (held(&mut read).await?, wanted(&mut read).await?)
    };
    for row in rows {
        let comic = row.kind == "comic" || row.kind == "manga";
        let works: Vec<i64> = serde_json::from_str(&row.works)?;
        let here = if comic {
            shelf.series.get(&row.key).copied()
        } else {
            works
                .iter()
                .find_map(|work| shelf.works.get(&(row.kind.clone(), *work)).copied())
        };
        let (all_here, lacks) = if comic {
            match book_release::comic_with_count(pool, row.id).await? {
                Some((wanted, count)) => (
                    !book_search::comic_missing(&wanted, count),
                    book_release::missing_volumes(&wanted, count),
                ),
                // Taken off the list since it was read.
                None => continue,
            }
        } else {
            (here.is_some(), None)
        };
        let index = here.unwrap_or_else(|| {
            shelf.titles.push(Title {
                id: format!("{}{}", if comic { "wc" } else { "wb" }, row.id),
                kind: row.kind.clone(),
                title: row.title.clone(),
                author: None,
                state: Stands::Missing,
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
                libraries: row.library.iter().cloned().collect(),
                newest: 0,
                lacks: Vec::new(),
            });
            shelf.titles.len() - 1
        });
        let title = &mut shelf.titles[index];
        title.author = title.author.take().or(row.author);
        title.monitored = Some(row.monitored);
        title.wanted_cover = row.cover;
        if comic {
            title.wanted_comic_id = Some(row.id);
        } else {
            title.wanted_book_id = Some(row.id);
        }
        title.missing = lacks.as_ref().map(Vec::len);
        title.lacks = lacks.unwrap_or_default();
        title.state = match (row.taken, all_here, row.monitored) {
            (true, ..) => Stands::Downloading,
            (_, true, _) => Stands::InLibrary,
            (.., true) => Stands::Missing,
            (.., false) => Stands::Unmonitored,
        };
    }
    Ok(shelf.titles)
}

/// `GET /api/v1/manage/books/titles`.
pub(super) async fn list(
    State(pool): State<SqlitePool>,
    Query(which): Query<Which>,
) -> Result<Json<Titles>, ApiError> {
    let mut titles = everything(&pool).await?;
    titles.retain(|t| {
        which.kind.is_none_or(|kind| t.is(kind))
            && which
                .library
                .as_ref()
                .is_none_or(|name| t.libraries.contains(name))
    });
    let count = |show| titles.iter().filter(|t| t.shown_for(show)).count();
    let counts = Tally {
        all: titles.len(),
        in_library: count(Narrow::InLibrary),
        downloading: count(Narrow::Downloading),
        missing: count(Narrow::Missing),
        unmonitored: count(Narrow::Unmonitored),
        wanted: count(Narrow::Wanted),
        problems: count(Narrow::Problems),
    };
    let words = which.q.as_deref().unwrap_or_default().trim().to_lowercase();
    titles.retain(|t| {
        let has = |text: &str| text.to_lowercase().contains(&words);
        which.show.is_none_or(|show| t.shown_for(show))
            && (has(&t.title) || t.author.as_deref().is_some_and(has))
    });
    titles.sort_by_cached_key(|t| (t.title.to_lowercase(), t.id.clone()));
    // Each sort is stable, so titles alike in it stay by title.
    match which.sort {
        Order::Title => {}
        Order::Author => titles.sort_by_cached_key(|t| {
            let author = t.author.as_deref().unwrap_or_default().to_lowercase();
            (author.is_empty(), author)
        }),
        Order::Newest => titles.sort_by_key(|t| std::cmp::Reverse(t.newest)),
        Order::Size => titles.sort_by_key(|t| std::cmp::Reverse(t.size)),
    }
    let limit = which.limit.unwrap_or(PAGE).clamp(1, MOST);
    Ok(Json(Titles {
        total: titles.len(),
        counts,
        items: titles
            .into_iter()
            .skip(which.offset)
            .take(usize::try_from(limit).unwrap_or(0))
            .collect(),
    }))
}

/// One title, with all there is to say of it.
#[derive(Debug, Serialize)]
pub(super) struct Whole {
    title: Title,
    files: Vec<File>,
    /// The wanted volumes that aren't here, as written, in order.
    missing_volumes: Vec<String>,
    /// How the wanted one is getting on, with how its last search went.
    progress: Option<Progress>,
}

/// `GET /api/v1/manage/books/titles/{id}`.
pub(super) async fn one(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
) -> Result<Json<Whole>, ApiError> {
    let title = everything(&pool)
        .await?
        .into_iter()
        .find(|t| t.id == id || t.wanted_name().as_deref() == Some(&id))
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "it isn't in a library or on the wanted list",
            )
        })?;
    let held_as = match title.id.split_at(1) {
        ("s", id) => format!("comics:s{id}"),
        ("c", id) => format!("comics:w{id}"),
        ("a", id) => format!("audiobooks:w{id}"),
        ("b", id) => format!("books:w{id}"),
        _ => String::new(),
    };
    let files: Vec<File> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {FILES} SELECT edition AS id, id AS \"of\", library, rel_path AS path, format, size,
             problem
         FROM files WHERE id = ? ORDER BY chapter, series_order IS NULL, series_order, rel_path"
    )))
    .bind(held_as)
    .fetch_all(&pool)
    .await?;
    let target = title
        .wanted_book_id
        .map(Target::Book)
        .or(title.wanted_comic_id.map(Target::Comic));
    let progress = match target {
        Some(target) => progress::of_book(&pool, target).await?,
        None => None,
    };
    Ok(Json(Whole {
        missing_volumes: title
            .lacks
            .iter()
            .take(MOST_NAMED)
            .map(f64::to_string)
            .collect(),
        title,
        files,
        progress,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Monitor,
    Unmonitor,
    /// Off the wanted list; nothing on disk is touched.
    Remove,
}

/// `POST /api/v1/manage/books/selection`'s body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    action: Action,
    /// Wanted books and audiobooks.
    books: Vec<i64>,
    /// Wanted comics.
    comics: Vec<i64>,
}

/// How many changed: those on the list that weren't so already.
#[derive(Debug, Serialize)]
pub(super) struct Changed {
    changed: u64,
}

/// `POST /api/v1/manage/books/selection`.
pub(super) async fn change(
    State(pool): State<SqlitePool>,
    body: Result<Json<Selection>, JsonRejection>,
) -> Result<Json<Changed>, ApiError> {
    let Json(asked) = body.map_err(|err| ApiError::new(err.status(), err.body_text()))?;
    if !(1..=MOST_CHANGED).contains(&(asked.books.len() + asked.comics.len())) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "change 1 to 500 titles at once",
        ));
    }
    let mut tx = crate::db::write(&pool).await?;
    let mut changed = 0;
    for (table, ids) in [
        ("wanted_books", &asked.books),
        ("wanted_comics", &asked.comics),
    ] {
        let these = "id IN (SELECT value FROM json_each(?))";
        let sql = match asked.action {
            Action::Monitor => {
                format!("UPDATE {table} SET monitored = 1 WHERE {these} AND monitored = 0")
            }
            Action::Unmonitor => {
                format!("UPDATE {table} SET monitored = 0 WHERE {these} AND monitored = 1")
            }
            Action::Remove => format!("DELETE FROM {table} WHERE {these}"),
        };
        changed += sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(serde_json::to_string(ids)?)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    Ok(Json(Changed { changed }))
}

#[cfg(test)]
mod tests;
