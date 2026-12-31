//! Files in a library's trash folder that nothing has recorded: Melete was stopped between moving
//! one there and writing that down, or someone put it there by hand. They're recorded where they
//! are, so they're listed, can be put back, and are deleted 30 days after they were found rather
//! than staying forever. Nothing is moved here.
//!
//! A move under way isn't taken for one that was cut off: a file is left alone until a day after
//! its last change of place (its `ctime`), and nothing is looked at while the trash is in use.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;

use super::*;
use crate::library::health;

/// How long a file is in the trash folder without a record before it's taken for forgotten.
const SETTLED_SECONDS: i64 = 24 * 3600;

/// A file in a trash folder with no record.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    trash_path: String,
    size: i64,
}

/// Records each file in the libraries' trash folders that has no record; how many. A library
/// that isn't responding is left for the next look.
pub async fn record_unrecorded(pool: &SqlitePool) -> anyhow::Result<usize> {
    record_in_place_since(pool, unix_now() - SETTLED_SECONDS).await
}

/// [`record_unrecorded`] for files that have been where they are since before `before`.
async fn record_in_place_since(pool: &SqlitePool, before: i64) -> anyhow::Result<usize> {
    // Two libraries can have the same folder, which has one trash.
    let libraries: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT min(id), name, path FROM libraries WHERE configured = 1 GROUP BY path ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let mut recorded = 0;
    for (id, name, path) in libraries {
        let _one_at_a_time = TRASH_LOCK.lock().await;
        let known: HashSet<String> = sqlx::query_scalar(
            "SELECT t.trash_path FROM trashed_files t JOIN libraries l ON l.id = t.library_id
             WHERE l.path = ? AND t.deleted_at IS NULL AND t.restored_at IS NULL",
        )
        .bind(&path)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
        let root = PathBuf::from(path);
        let at = root.clone();
        match health::within(&at, TRASH_LIMIT, move || look(&root, &known, before)).await {
            Ok(Ok(found)) => recorded += record(pool, id, &name, &found).await?,
            Ok(Err(err)) => {
                tracing::warn!(library = name, error = %err, "couldn't read the trash folder");
            }
            Err(down) => tracing::debug!(library = name, why = down.why, "trash not looked at"),
        }
    }
    Ok(recorded)
}

/// The regular files under `root`'s trash folder that aren't `known` and have been there since
/// before `before`. Links are neither followed nor listed. Blocking.
fn look(root: &Path, known: &HashSet<String>, before: i64) -> std::io::Result<Vec<Found>> {
    let trash = root.join(TRASH);
    match std::fs::symlink_metadata(&trash) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => return Ok(Vec::new()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    }
    let mut found = Vec::new();
    let mut folders = vec![trash];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let (path, kind) = (entry.path(), entry.file_type()?);
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            // A name that isn't text can't be recorded.
            let Some(rel) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                continue;
            };
            if !kind.is_file() || known.contains(rel) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.file_type().is_file() && meta.ctime() < before {
                found.push(Found {
                    trash_path: rel.to_owned(),
                    size: i64::try_from(meta.len()).unwrap_or(i64::MAX),
                });
            }
        }
    }
    found.sort_by(|a, b| a.trash_path.cmp(&b.trash_path));
    Ok(found)
}

/// Where a file in the trash was in its library: its path under the folder the trash gave it, or
/// for one in a folder the trash didn't make, its path under the trash folder.
fn came_from(trash_path: &str) -> Option<&str> {
    let path = trash_path.strip_prefix(TRASH)?.strip_prefix('/')?;
    Some(match path.split_once('/') {
        Some((folder, rest)) if made_by_the_trash(folder) => rest,
        _ => path,
    })
}

/// Whether `folder` is named as the trash names its own: a download's id, or why, when and which
/// (`removed-1700000000-m12`).
fn made_by_the_trash(folder: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if number(folder) {
        return true;
    }
    let mut parts = folder.splitn(3, '-');
    let (why, when, which) = (parts.next(), parts.next(), parts.next().unwrap_or_default());
    let which = match why {
        Some("removed") => which.strip_prefix(['m', 's']).unwrap_or_default(),
        Some("compressed" | "found") => which,
        _ => return false,
    };
    when.is_some_and(number) && number(which)
}

/// Records what was found, as in the trash from now; how many.
async fn record(
    pool: &SqlitePool,
    library_id: i64,
    library: &str,
    found: &[Found],
) -> anyhow::Result<usize> {
    if found.is_empty() {
        return Ok(0);
    }
    let at = unix_now();
    let mut recorded = 0;
    let mut tx = crate::db::write(pool).await?;
    for file in found {
        let Some(rel_path) = came_from(&file.trash_path) else {
            continue;
        };
        sqlx::query(
            "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
                 replaced_by, trashed_at, reason, unrecorded)
             VALUES (?, ?, ?, ?, NULL, '', ?, 'removed', 1)",
        )
        .bind(library_id)
        .bind(rel_path)
        .bind(&file.trash_path)
        .bind(file.size)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        recorded += 1;
    }
    tx.commit().await?;
    for file in found {
        tracing::info!(
            library,
            path = file.trash_path,
            bytes = file.size,
            "found in the trash folder without a record; listed, and deleted in 30 days"
        );
    }
    Ok(recorded)
}

#[cfg(test)]
mod tests;
