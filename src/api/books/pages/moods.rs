//! The mood of a book's or comic's chapters and scenes, for a reader app to set its light and
//! sound by: set by hand by an admin, else as a small file beside the book gives them
//! (`Dune.epub.moods.json` beside `Dune.epub`, in the shape this answers). A mood starts at a
//! chapter, a block of one or a comic's page, and lasts until the next one or the chapter's end.
//! The file is only read, on each request; nothing is ever written beside a book.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::text::{chapter_file, chapter_number};
use super::{Edition, Pages, edition, listen, not_found, page_file, page_number};

/// The largest file read.
const MOST_BYTES: u64 = 256 << 10;
/// Most moods an edition has.
const MOST: usize = 2_000;
/// The last block one can start at, past what a chapter is served with.
const LAST_BLOCK: i64 = 100_000;

/// What a scene feels like: a small set an app can have a look and a sound for each of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
enum Feeling {
    Calm,
    Warm,
    Joyful,
    Sad,
    Tense,
    Dark,
    Eerie,
    Grand,
}

/// One mood: where it starts, what it is and how strong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::api) struct Mood {
    /// The chapter (`chapters/c000.json`) or page (`p000.jpg`), as the manifest names it.
    href: String,
    /// The chapter's block it starts at; 0 for its start, and for a page.
    #[serde(default)]
    block: i64,
    mood: Feeling,
    /// 1 faint, 2 clear, 3 strong.
    #[serde(default = "clear")]
    intensity: i64,
}

fn clear() -> i64 {
    2
}

/// An edition's moods in reading order, and where they're from.
#[derive(Debug, Serialize)]
pub(in crate::api) struct Moods {
    /// `hand` or `file`; none when there are none.
    from: Option<&'static str>,
    moods: Vec<Mood>,
}

/// Moods as sent or as a file holds them. A file saved from what's answered carries more
/// (`from`), which is ignored.
#[derive(Debug, Deserialize)]
pub(in crate::api) struct Given {
    moods: Vec<Mood>,
}

/// A mood's place: its chapter or page, and the block.
type Place = (i64, i64);

/// `GET /api/v1/books/editions/{id}/moods`.
pub(in crate::api::books) async fn one(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<Moods>, ApiError> {
    let edition = readable(&state.pool, &current, id).await?;
    Ok(Json(moods(&state.pool, &edition).await?))
}

/// `PUT /api/v1/manage/books/editions/{id}/moods`: these instead of any set by hand before; an
/// empty list leaves the edition to its file.
pub(in crate::api) async fn put(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
    Json(given): Json<Given>,
) -> Result<Json<Moods>, ApiError> {
    let edition = readable(&pool, &current, id).await?;
    let parts = parts(&pool, &edition).await?;
    let placed = placed(&edition, parts, given.moods)
        .map_err(|why| ApiError::new(StatusCode::BAD_REQUEST, why))?;
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM book_moods WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for ((part, block), mood) in &placed {
        sqlx::query(
            "INSERT INTO book_moods (edition_id, part, block, mood, intensity)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(part)
        .bind(block)
        .bind(mood.mood)
        .bind(mood.intensity)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(moods(&pool, &edition).await?))
}

/// The book or comic `id` the person may read, or a 404: an audiobook has none.
async fn readable(pool: &SqlitePool, current: &CurrentUser, id: i64) -> Result<Edition, ApiError> {
    edition(pool, current, id)
        .await?
        .filter(|e| !listen::is_audio(&e.format))
        .ok_or_else(not_found)
}

/// The edition's moods: those set by hand when there are any, else its file's.
async fn moods(pool: &SqlitePool, edition: &Edition) -> Result<Moods, ApiError> {
    let parts = parts(pool, edition).await?;
    // Past the end when the file has changed since: a shorter edition has fewer chapters.
    let kept: Vec<(i64, i64, Feeling, i64)> = sqlx::query_as(
        "SELECT part, block, mood, intensity FROM book_moods
         WHERE edition_id = ? AND part < ? ORDER BY part, block",
    )
    .bind(edition.id)
    .bind(parts)
    .fetch_all(pool)
    .await?;
    if !kept.is_empty() {
        let moods = kept
            .into_iter()
            .map(|(part, block, mood, intensity)| {
                Ok(Mood {
                    href: name(edition, usize::try_from(part)?),
                    block,
                    mood,
                    intensity,
                })
            })
            .collect::<Result<_, std::num::TryFromIntError>>()?;
        return Ok(Moods {
            from: Some("hand"),
            moods,
        });
    }
    let moods = match beside(edition).await? {
        Some(given) => placed(edition, parts, given.moods).unwrap_or_else(|why| {
            tracing::warn!(edition = edition.id, why, "a book's moods file isn't used");
            BTreeMap::new()
        }),
        None => BTreeMap::new(),
    };
    Ok(Moods {
        from: (!moods.is_empty()).then_some("file"),
        moods: moods.into_values().collect(),
    })
}

/// How many chapters or pages the edition has.
async fn parts(pool: &SqlitePool, edition: &Edition) -> Result<i64, ApiError> {
    let count = if edition.format == "epub" {
        "SELECT count(*) FROM book_chapters WHERE edition_id = ?"
    } else {
        "SELECT count(*) FROM book_pages WHERE edition_id = ?"
    };
    Ok(sqlx::query_scalar(count)
        .bind(edition.id)
        .fetch_one(pool)
        .await?)
}

/// What the manifest calls chapter or page `number`.
fn name(edition: &Edition, number: usize) -> String {
    if edition.format == "epub" {
        chapter_file(number)
    } else {
        page_file(number)
    }
}

/// `given` by place, in reading order, or why it can't be kept.
fn placed(
    edition: &Edition,
    parts: i64,
    given: Vec<Mood>,
) -> Result<BTreeMap<Place, Mood>, &'static str> {
    if given.len() > MOST {
        return Err("more than 2,000 moods");
    }
    let book = edition.format == "epub";
    let mut placed = BTreeMap::new();
    for mood in given {
        let number = if book {
            chapter_number(&mood.href)
        } else {
            page_number(&mood.href)
        };
        let part = number
            .and_then(|n| i64::try_from(n).ok())
            .filter(|n| *n < parts)
            .ok_or("href isn't a chapter or page of this edition")?;
        if !(0..=LAST_BLOCK).contains(&mood.block) || (!book && mood.block != 0) {
            return Err("block isn't one of the chapter's, or a page was given one");
        }
        if !(1..=3).contains(&mood.intensity) {
            return Err("intensity is 1, 2 or 3");
        }
        if placed.insert((part, mood.block), mood).is_some() {
            return Err("two moods start at the same place");
        }
    }
    Ok(placed)
}

/// What the file beside the edition gives; none when there's no such file or it can't be read.
/// A 503 while the library isn't responding.
async fn beside(edition: &Edition) -> Result<Option<Given>, ApiError> {
    let root = PathBuf::from(&edition.root);
    let (at, file) = (root.clone(), format!("{}.moods.json", edition.rel_path));
    let read = crate::library::health::within(&root, crate::library::health::LIMIT, move || {
        read_beside(&at, &file)
    })
    .await
    .map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "the library isn't responding",
        )
    })?;
    Ok(read.unwrap_or_else(|err| {
        tracing::warn!(
            edition = edition.id,
            error = format!("{err:#}"),
            "a book's moods file isn't used"
        );
        None
    }))
}

/// Reads the moods file `file` in the library at `root`: a file in the library itself (a link
/// out of it isn't followed), no larger than [`MOST_BYTES`].
fn read_beside(root: &Path, file: &str) -> anyhow::Result<Option<Given>> {
    let path = match std::fs::canonicalize(root.join(file)) {
        Ok(path) => path,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    anyhow::ensure!(
        path.starts_with(std::fs::canonicalize(root)?) && std::fs::metadata(&path)?.is_file(),
        "it isn't a file in the library"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() as u64 <= MOST_BYTES,
        "it's larger than {MOST_BYTES} bytes"
    );
    Ok(Some(serde_json::from_slice(&bytes)?))
}
