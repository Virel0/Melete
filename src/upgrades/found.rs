//! Moving files an admin picked from the report of files that don't look right
//! ([`crate::library::odd`]) to their library's trash: only a regular file inside its library,
//! only while it's still the size and age it was noted with, never over anything, and one of two
//! copies only while the other is there, before and after. Each is recorded so it can be put back,
//! and is deleted 30 days later with the rest of the trash. A folder is never moved.

use super::*;
use crate::library::health::{self, Settled};

/// What moving the picked files did.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct FoundMoved {
    /// Files moved to the trash.
    pub moved: usize,
    /// Their size together, in bytes.
    pub size: i64,
    /// Those left where they are.
    pub left: Vec<LeftAlone>,
}

/// A picked file that wasn't moved.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LeftAlone {
    pub id: i64,
    /// Its path in the library.
    pub path: String,
    /// Why, in words.
    pub why: String,
}

#[derive(Clone, sqlx::FromRow)]
struct FoundRow {
    id: i64,
    library_id: i64,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: Option<i64>,
    folder: bool,
    /// For one of two copies: the other's library folder, path and age.
    other_root: Option<String>,
    other_rel_path: Option<String>,
    other_modified_at: Option<i64>,
}

impl FoundRow {
    /// Whether the other copy of a file kept twice is still there as it was; true of any other
    /// file. Blocking.
    fn other_is_there(&self) -> bool {
        let (Some(root), Some(rel_path), Some(modified)) = (
            &self.other_root,
            &self.other_rel_path,
            self.other_modified_at,
        ) else {
            return true;
        };
        let root = Path::new(root);
        inside(root, rel_path).is_some_and(|other| {
            really_inside(root, &other).is_ok() && as_scanned(&other, self.size, modified)
        })
    }
}

/// Moves the files of the findings `ids` to their libraries' trash, one after another. One that
/// can't be moved is left with the reason and the rest go on; an id no longer in the report is
/// passed over.
pub async fn trash_found(pool: &SqlitePool, ids: &[i64]) -> anyhow::Result<FoundMoved> {
    let mut done = FoundMoved::default();
    for id in ids {
        let _one_at_a_time = TRASH_LOCK.lock().await;
        let row: Option<FoundRow> = sqlx::query_as(
            "SELECT f.id, f.library_id, l.path AS root, f.rel_path, f.size, f.modified_at,
                 f.kind = 'empty_folder' AS folder, o.path AS other_root, f.other_rel_path,
                 f.other_modified_at
             FROM library_findings f JOIN libraries l ON l.id = f.library_id
             LEFT JOIN libraries o ON o.id = f.other_library_id WHERE f.id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?;
        let Some(row) = row else {
            continue;
        };
        match move_found(pool, &row).await? {
            Ok(()) => {
                done.moved += 1;
                done.size += row.size;
            }
            Err(why) => done.left.push(LeftAlone {
                id: row.id,
                path: row.rel_path,
                why,
            }),
        }
    }
    Ok(done)
}

/// Moves one file and records it; why not, when it stays.
async fn move_found(pool: &SqlitePool, row: &FoundRow) -> anyhow::Result<Result<(), String>> {
    if row.folder {
        return Ok(Err("it's a folder; only files go to the trash".into()));
    }
    let Some(modified) = row.modified_at else {
        return Ok(Err("scan its library again first".into()));
    };
    let root = PathBuf::from(&row.root);
    let trash_path = format!("{TRASH}/found-{}-{}/{}", unix_now(), row.id, row.rel_path);
    let (Some(from), Some(to)) = (inside(&root, &row.rel_path), inside(&root, &trash_path)) else {
        return Ok(Err("its path isn't a plain one inside the library".into()));
    };
    let (from_moved, to_moved) = (from.clone(), to.clone());
    let (pool_after, row_after, size) = (pool.clone(), row.clone(), row.size);
    let asked = row.clone();
    let settled = health::settle(
        &from.clone(),
        TRASH_LIMIT,
        move || {
            if std::fs::symlink_metadata(&from)
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            {
                return Err("it isn't there any more".into());
            }
            really_inside(&root, &from)?;
            if !as_scanned(&from, size, modified) {
                return Err("it has changed since it was noted; scan its library again".into());
            }
            if !asked.other_is_there() {
                return Err("the other copy has changed or isn't there any more".into());
            }
            move_as_scanned(&from, &to, size, modified)?;
            if asked.other_is_there() {
                return Ok(());
            }
            // They were one file, reached by two paths.
            crate::transfer::move_without_replacing(&to, &from).map_err(|err| {
                format!(
                    "the other copy went with it, and it couldn't be put back from {}: {err}",
                    to.display()
                )
            })?;
            Err("the other copy is this same file, reached another way".into())
        },
        move |moved| async move {
            if let Err(why) = moved {
                return Ok(Err(why));
            }
            match record(&pool_after, &row_after, &trash_path).await {
                Ok(in_use) => {
                    tracing::info!(
                        path = row_after.rel_path,
                        bytes = row_after.size,
                        "moved to the trash from the files that don't look right"
                    );
                    if in_use {
                        crate::jobs::request_rescan();
                    }
                    Ok(Ok(()))
                }
                Err(err) => {
                    // Unrecorded, it would sit in the trash forever: put it back.
                    put_back(from_moved, to_moved, &err).await?;
                    Err(anyhow::Error::from(err))
                }
            }
        },
    )
    .await;
    match settled {
        Settled::Done(moved) => moved,
        Settled::Refused(down) => Ok(Err(format!("{}: {}", down.saying(), down.why))),
        Settled::StillOut(down) => Ok(Err(format!(
            "moving it is taking long, and {}; it's in the trash once the move finishes",
            down.saying()
        ))),
    }
}

/// Refuses a file whose folder, its links followed, isn't inside the library. Blocking.
fn really_inside(root: &Path, file: &Path) -> Result<(), String> {
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|err| err.to_string());
    let folder = real(file.parent().unwrap_or(root))?;
    if folder.starts_with(real(root)?) {
        Ok(())
    } else {
        Err("its folder is a link out of the library".into())
    }
}

/// Records the file as trashed, takes it out of the report and marks it gone from the library
/// where something used it (a video that couldn't be opened, say), in one transaction; whether
/// something did.
async fn record(pool: &SqlitePool, row: &FoundRow, trash_path: &str) -> sqlx::Result<bool> {
    let at = unix_now();
    let mut tx = crate::db::write(pool).await?;
    sqlx::query(
        "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
             replaced_by, trashed_at, reason)
         VALUES (?, ?, ?, ?, NULL, '', ?, 'removed')",
    )
    .bind(row.library_id)
    .bind(&row.rel_path)
    .bind(trash_path)
    .bind(row.size)
    .bind(at)
    .execute(&mut *tx)
    .await?;
    let mut in_use = false;
    for table in [
        "media_files",
        "media_extras",
        "music_tracks",
        "book_editions",
    ] {
        let gone = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET missing_since = ?
             WHERE library_id = ? AND rel_path = ? AND missing_since IS NULL"
        )))
        .bind(at)
        .bind(row.library_id)
        .bind(&row.rel_path)
        .execute(&mut *tx)
        .await?;
        in_use |= gone.rows_affected() > 0;
    }
    sqlx::query("DELETE FROM library_findings WHERE id = ?")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(in_use)
}

#[cfg(test)]
mod tests;
