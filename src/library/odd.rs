//! Files in a library that nothing uses, or that aren't what they look like: programs beside the
//! media, leftovers of old tools, empty folders, what isn't recognised, and media that can't be
//! opened, is really something else, or is kept twice ([`super::twice`]). A whole scan notes them
//! as it passes ([`Stray`]), and once new files are read, those that couldn't be are looked at
//! ([`check_unreadable`]).
//!
//! It's a report for an admin. Nothing here changes, moves or deletes a file; an admin can move
//! picked ones to the trash ([`crate::upgrades::trash_found`]).

use std::path::PathBuf;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::contents;
use crate::db::unix_now;

mod names;

pub(super) use names::{by_name, set_apart};

/// Most noted in one library: a folder of something else entirely isn't listed file by file.
const AT_MOST: usize = 2_000;
/// Most unreadable files opened in one library to see what they are, videos first.
const LOOKED_AT: i64 = 2_000;

/// Why a file is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    /// Media by its name, something else by what's in it.
    NotWhatItSays,
    /// A program, a shortcut or a script.
    Runs,
    /// Media that's damaged or cut short: it can't be opened, or the fuller check found it so.
    Damaged,
    /// The same as another file, byte for byte.
    SameTwice,
    /// Half a file, or an archive nothing opens.
    Leftover,
    /// A folder with nothing in it.
    EmptyFolder,
    /// A kind of file Melete doesn't know.
    Unknown,
}

/// One file or folder a scan has no use for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stray {
    pub(super) rel_path: String,
    pub(super) kind: Kind,
    pub(super) why: String,
    pub(super) size: i64,
    /// When it was last changed, in Unix seconds; None for a folder.
    pub(super) modified: Option<i64>,
    /// The other copy, for one kept twice.
    pub(super) other: Option<Other>,
}

/// The copy that isn't listed of a file kept twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Other {
    pub(super) library_id: i64,
    pub(super) rel_path: String,
    pub(super) modified: i64,
}

/// A finding, as it's listed.
#[derive(Debug, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Finding {
    pub id: i64,
    /// The library's name.
    pub library: String,
    /// Its path in the library.
    pub path: String,
    pub kind: Kind,
    /// Why it's listed, in plain words.
    pub why: String,
    /// In bytes; 0 for a folder.
    pub size: i64,
    /// When it was first noted, in Unix seconds.
    pub found_at: i64,
}

/// Notes what a whole scan of the library passed over, in place of what the last one did. The
/// scan goes on when that fails.
pub(super) async fn note_strays(pool: &SqlitePool, library_id: i64, mut strays: Vec<Stray>) {
    strays.sort_by(|a, b| (a.kind, &a.rel_path).cmp(&(b.kind, &b.rel_path)));
    strays.truncate(AT_MOST);
    let noted = crate::db::retry_busy("noting unused files", || {
        replace(
            pool,
            library_id,
            &strays,
            "('runs', 'leftover', 'empty_folder', 'unknown')",
        )
    })
    .await;
    if let Err(err) = noted {
        tracing::warn!(error = %err, "couldn't note the files nothing uses");
    }
}

/// Puts `found` in place of the library's findings of `kinds` (an SQL list): one still there
/// keeps when it was first noted and, while it's the same kind, that it was dismissed.
pub(super) async fn replace(
    pool: &SqlitePool,
    library_id: i64,
    found: &[Stray],
    kinds: &'static str,
) -> sqlx::Result<()> {
    let paths: Vec<&str> = found.iter().map(|s| s.rel_path.as_str()).collect();
    let mut tx = crate::db::write(pool).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM library_findings WHERE library_id = ? AND kind IN {kinds}
             AND rel_path NOT IN (SELECT value FROM json_each(?))"
    )))
    .bind(library_id)
    .bind(serde_json::to_string(&paths).unwrap_or_default())
    .execute(&mut *tx)
    .await?;
    let now = unix_now();
    for stray in found {
        sqlx::query(
            "INSERT INTO library_findings (library_id, rel_path, kind, why, size, found_at,
                 modified_at, other_library_id, other_rel_path, other_modified_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (library_id, rel_path) DO UPDATE SET
                 found_at = CASE WHEN kind = excluded.kind THEN found_at ELSE excluded.found_at END,
                 dismissed_at = CASE WHEN kind = excluded.kind THEN dismissed_at END,
                 kind = excluded.kind, why = excluded.why, size = excluded.size,
                 modified_at = excluded.modified_at, other_library_id = excluded.other_library_id,
                 other_rel_path = excluded.other_rel_path,
                 other_modified_at = excluded.other_modified_at",
        )
        .bind(library_id)
        .bind(&stray.rel_path)
        .bind(stray.kind)
        .bind(&stray.why)
        .bind(stray.size)
        .bind(now)
        .bind(stray.modified)
        .bind(stray.other.as_ref().map(|o| o.library_id))
        .bind(stray.other.as_ref().map(|o| o.rel_path.as_str()))
        .bind(stray.other.as_ref().map(|o| o.modified))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// A file that couldn't be read when it was new.
#[derive(sqlx::FromRow)]
struct Unreadable {
    library_id: i64,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: i64,
    /// Whether it's a video, which ffprobe's word is enough to call damaged. A track without
    /// tags or a book in a format that isn't read may be fine.
    video: bool,
}

/// Looks at each library file that couldn't be read when it was new: one that's really something
/// else is noted as that, and a video that can't be opened as damaged, with those the fuller
/// check ([`super::full_check`]) found damaged. A library that isn't
/// responding keeps what was noted.
pub async fn check_unreadable(pool: &SqlitePool) -> anyhow::Result<()> {
    let files: Vec<Unreadable> = sqlx::query_as(
        "SELECT x.library_id, l.path AS root, x.rel_path, x.size, x.modified_at, x.video
         FROM (
             SELECT *, row_number() OVER (
                 PARTITION BY library_id ORDER BY video DESC, rel_path) AS nth FROM (
             SELECT f.library_id, f.rel_path, f.size, f.modified_at, 1 AS video
             FROM media_files f JOIN media_probes p ON p.file_id = f.id
             WHERE f.missing_since IS NULL AND p.error IS NOT NULL
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 1 FROM media_extras
             WHERE missing_since IS NULL AND probe_error IS NOT NULL
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 0 FROM music_tracks
             WHERE missing_since IS NULL AND tagged = 0
             UNION ALL
             SELECT library_id, rel_path, size, modified_at, 0 FROM book_editions
             WHERE missing_since IS NULL AND read_error IS NOT NULL)) x
         JOIN libraries l ON l.id = x.library_id
         WHERE x.nth <= ? ORDER BY x.library_id, x.nth",
    )
    .bind(LOOKED_AT)
    .fetch_all(pool)
    .await?;
    let libraries: Vec<i64> = sqlx::query_scalar("SELECT id FROM libraries")
        .fetch_all(pool)
        .await?;
    for id in libraries {
        let mut found = Vec::new();
        let mut answered = true;
        for file in files.iter().filter(|f| f.library_id == id) {
            match look(file).await {
                Ok(Some(stray)) => found.push(stray),
                Ok(None) => {}
                Err(()) => {
                    answered = false;
                    break;
                }
            }
        }
        if answered {
            let known: Vec<String> = found.iter().map(|f| f.rel_path.clone()).collect();
            let read_whole = super::full_check::damaged(pool, id, LOOKED_AT).await?;
            found.extend(
                read_whole
                    .into_iter()
                    .filter(|f| !known.contains(&f.rel_path)),
            );
            crate::db::retry_busy("noting unreadable files", || {
                replace(pool, id, &found, "('not_what_it_says', 'damaged')")
            })
            .await?;
        }
    }
    Ok(())
}

/// What one unreadable file is; an error when its library isn't responding.
async fn look(file: &Unreadable) -> Result<Option<Stray>, ()> {
    let path = PathBuf::from(&file.root).join(&file.rel_path);
    let name = file
        .rel_path
        .rsplit('/')
        .next()
        .unwrap_or(&file.rel_path)
        .to_owned();
    let (named, at) = (name.clone(), path.clone());
    let read = super::health::within(&path, super::health::LIMIT, move || {
        contents::wrong(&named, &at)
    })
    .await
    .map_err(|_| ())?;
    let stray = |kind, why| {
        Some(Stray {
            rel_path: file.rel_path.clone(),
            kind,
            why,
            size: file.size,
            modified: Some(file.modified_at),
            other: None,
        })
    };
    Ok(match read {
        // Gone or unreadable since: the next scan's to say.
        Err(_) => None,
        Ok(Some(wrong)) => stray(Kind::NotWhatItSays, wrong.why),
        Ok(None) if file.video => stray(
            Kind::Damaged,
            format!("{name} can't be opened: it's damaged or cut short"),
        ),
        Ok(None) => None,
    })
}

/// What's noted in every library, the most telling kinds first: what an admin dismissed when
/// `dismissed`, else the rest.
pub async fn list(pool: &SqlitePool, dismissed: bool) -> sqlx::Result<Vec<Finding>> {
    let mut found: Vec<Finding> = sqlx::query_as(
        "SELECT f.id, l.name AS library, f.rel_path AS path, f.kind, f.why, f.size, f.found_at
         FROM library_findings f JOIN libraries l ON l.id = f.library_id
         WHERE (f.dismissed_at IS NOT NULL) = ?
         ORDER BY l.name, f.rel_path",
    )
    .bind(dismissed)
    .fetch_all(pool)
    .await?;
    found.sort_by_key(|f| f.kind);
    Ok(found)
}

/// Dismisses the findings `ids`, or brings them back; how many changed.
pub async fn dismiss(pool: &SqlitePool, ids: &[i64], dismissed: bool) -> sqlx::Result<u64> {
    let done = sqlx::query(
        "UPDATE library_findings SET dismissed_at = ?1
         WHERE id IN (SELECT value FROM json_each(?2)) AND (dismissed_at IS NULL) = ?3",
    )
    .bind(dismissed.then(unix_now))
    .bind(serde_json::to_string(ids).unwrap_or_default())
    .bind(dismissed)
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// How many findings nobody dismissed, and how many of those could be run or aren't what they
/// say.
pub async fn waiting(pool: &SqlitePool) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "SELECT count(*), count(CASE WHEN kind IN ('runs', 'not_what_it_says') THEN 1 END)
         FROM library_findings WHERE dismissed_at IS NULL",
    )
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests;
