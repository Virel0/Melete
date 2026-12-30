//! A library whose folder is new and empty. An empty folder is what an unmounted share looks
//! like, so nothing is scanned in it or copied into it ([`super::health`]). When an admin says
//! the folder really is new, a small hidden file is put in it: it's no longer empty, so
//! everything treats it as any other library, and if its share is unmounted later the hidden
//! file goes with it, so an empty folder means what it always did. Should the share have been
//! unmounted already when it was started, the hidden file is in the folder underneath: once the
//! library has had files, a folder with only that in it counts as empty
//! ([`health::looks_unmounted`]).
//!
//! Only for a library Melete has never seen anything in: one that had files and is empty now
//! has lost its share, or its files, and starting it would record them all as gone.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use super::health::{self, EMPTY, LIMIT};

/// The hidden file put in the folder. Scans leave out names that start with a dot.
pub const MARKER: &str = ".melete-library";

/// What the hidden file says, to whoever finds it.
const WORDS: &str = "Melete put this file here so it can tell this folder from a share that \
isn't mounted, which looks empty. You can delete it once there are files in the library.\n";

/// Whether the library `l` ever had anything, as SQL.
const HAD_ANYTHING: &str = "(EXISTS (SELECT 1 FROM movies x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM series x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM media_files x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM music_albums x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM music_tracks x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM book_editions x WHERE x.library_id = l.id)
     OR EXISTS (SELECT 1 FROM trashed_files x WHERE x.library_id = l.id))";

/// The folders of the libraries that ever had anything.
pub async fn had_files(pool: &SqlitePool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT l.path FROM libraries l WHERE {HAD_ANYTHING}"
    )))
    .fetch_all(pool)
    .await
}

/// Whether library `id` ever had anything.
pub async fn had_anything(pool: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM libraries l WHERE l.id = ? AND {HAD_ANYTHING})"
    )))
    .bind(id)
    .fetch_one(pool)
    .await
}

/// Why a library wasn't started.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// There's no library of that name.
    NotFound,
    /// Melete has seen files in it before.
    HadFiles,
    /// Its folder has something in it already.
    NotEmpty,
    /// Its folder can't be read, or written to; why.
    Folder(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::NotFound => write!(f, "no such library"),
            Refused::HadFiles => write!(
                f,
                "this library had files before, so its folder being empty means they're gone or its share isn't mounted; mount it, or put the files back"
            ),
            Refused::NotEmpty => write!(f, "its folder isn't empty, so there's nothing to start"),
            Refused::Folder(why) => write!(f, "{why}"),
        }
    }
}

/// A library an admin can start.
#[derive(Debug, sqlx::FromRow)]
pub struct Waiting {
    pub id: i64,
    pub name: String,
    pub path: String,
}

/// The libraries whose folder is empty and that never had anything: those an admin can start.
pub async fn waiting(pool: &SqlitePool) -> sqlx::Result<Vec<Waiting>> {
    let never: Vec<Waiting> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.id, l.name, l.path FROM libraries l WHERE NOT {HAD_ANYTHING} ORDER BY l.name"
    )))
    .fetch_all(pool)
    .await?;
    Ok(never
        .into_iter()
        .filter(|w| {
            health::down_at(Path::new(&w.path)).is_some_and(|d| d.id == w.id && d.why == EMPTY)
        })
        .collect())
}

/// Starts the library `name`, whose folder is new and empty, then asks for it to be scanned.
pub async fn start(pool: &SqlitePool, name: &str) -> anyhow::Result<Result<(), Refused>> {
    let found: Option<(i64, String, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.id, l.path, {HAD_ANYTHING} FROM libraries l WHERE l.name = ?"
    )))
    .bind(name)
    .fetch_optional(pool)
    .await?;
    let Some((id, path, had)) = found else {
        return Ok(Err(Refused::NotFound));
    };
    if had {
        return Ok(Err(Refused::HadFiles));
    }
    let root = PathBuf::from(path);
    // Down for another reason (a folder that doesn't answer): it isn't touched.
    if let Some(down) = health::down_at(&root).filter(|d| d.why != EMPTY) {
        return Ok(Err(Refused::Folder(down.why)));
    }
    let at = root.clone();
    let marked = tokio::time::timeout(LIMIT, tokio::task::spawn_blocking(move || mark(&at))).await;
    match marked {
        Ok(marked) => {
            if let Err(refused) = marked? {
                return Ok(Err(refused));
            }
        }
        Err(_) => {
            return Ok(Err(Refused::Folder(format!(
                "its folder didn't answer within {} seconds",
                LIMIT.as_secs()
            ))));
        }
    }
    tracing::info!(library = name, "a new, empty library was started");
    health::check_one(pool, id, name, &root).await?;
    crate::jobs::request_folder_scan(id, None);
    Ok(Ok(()))
}

/// Puts the hidden file in the folder at `root`, when nothing is in it.
fn mark(root: &Path) -> Result<(), Refused> {
    let unread = |err: std::io::Error| Refused::Folder(format!("its folder can't be read: {err}"));
    match std::fs::read_dir(root).map_err(unread)?.next() {
        None => {}
        Some(Ok(_)) => return Err(Refused::NotEmpty),
        Some(Err(err)) => return Err(unread(err)),
    }
    // Never over anything: refused if the name is taken by now.
    std::fs::File::create_new(root.join(MARKER))
        .and_then(|mut file| file.write_all(WORDS.as_bytes()))
        .map_err(|err| {
            Refused::Folder(format!(
                "Melete can't write to its folder ({err}); check that it isn't mounted read-only and that Melete's user owns it"
            ))
        })
}

#[cfg(test)]
mod tests;
