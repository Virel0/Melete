//! The folders a download's copy makes, recorded before each is made, and taking a download's
//! part files and empty folders away again when it fails, is held back or is removed.

use super::*;

/// Makes `dir`, in the library at `root`, and any folders above it that are missing, recording each one before it's made
/// (`downloads.created_dirs`), so taking the download away again removes only folders it made,
/// across retries and restarts.
pub(crate) async fn make_dirs(
    pool: &SqlitePool,
    id: i64,
    root: &Path,
    dir: &Path,
) -> Result<(), Stop> {
    let probe = dir.to_path_buf();
    let missing: Vec<PathBuf> = blocking_in(dir, move || {
        Ok(probe
            .ancestors()
            .take_while(|d| std::fs::symlink_metadata(d).is_err())
            .map(Path::to_path_buf)
            .collect())
    })
    .await?;
    for folder in &missing {
        sqlx::query(
            "UPDATE downloads SET created_dirs = json_insert(created_dirs, '$[#]', ?1)
             WHERE id = ?2 AND NOT EXISTS (SELECT 1 FROM json_each(created_dirs) WHERE value = ?1)",
        )
        .bind(folder.to_string_lossy())
        .bind(id)
        .execute(pool)
        .await
        .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
    }
    let (library, at) = (root.to_path_buf(), dir.to_path_buf());
    blocking_in(dir, move || create_dirs_in(&library, &at)).await
}

/// Deletes the download's part files ([`delete_partials`]) and then the folders its copy made,
/// deepest first, each only if it's an empty folder inside a library; what it can't is logged
/// (scans skip part files, and an empty folder is in nobody's way).
pub(crate) async fn clean_up(pool: &SqlitePool, id: i64) {
    let recorded: Option<(String, String)> =
        sqlx::query_as("SELECT partials, created_dirs FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let Some((partials, created)) = recorded else {
        return;
    };
    let partials: Vec<String> = serde_json::from_str(&partials).unwrap_or_default();
    match delete_partials(pool, id, &partials).await {
        Ok((_, left)) if !left.is_empty() => {
            tracing::warn!(download = id, ?left, "left a download's part files");
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            download = id,
            error = format!("{err:#}"),
            "couldn't delete a download's part files"
        ),
    }
    let roots: Vec<String> = sqlx::query_scalar("SELECT path FROM libraries")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let mut created: Vec<PathBuf> = serde_json::from_str::<Vec<String>>(&created)
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .filter(|d| {
            d.is_absolute()
                && roots
                    .iter()
                    .any(|root| d.starts_with(root) && d != Path::new(root))
        })
        .collect();
    // Deepest first, so a folder is empty once the ones inside it are gone.
    created.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    let _ = blocking(move || {
        for dir in created {
            // A real folder only (never through a link), and remove_dir refuses a full one.
            if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
                let _ = std::fs::remove_dir(&dir);
            }
        }
        Ok(())
    })
    .await;
}

/// Whether `path` is download `id`'s own part file by its name alone: absolute, nothing like
/// "..", and named ".<file>.<id>.melete-part" for a non-empty file name.
fn own_partial(path: &Path, id: i64) -> bool {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix('.'))
        .and_then(|n| n.strip_suffix(&format!(".{id}.melete-part")))
        .is_some_and(|file| !file.is_empty())
}

/// Deletes a removed download's part files, and nothing else: each must be one it
/// recorded, named as its own ([`own_partial`]), inside a library folder, and a regular file
/// (never a link or a folder, whatever it points at). One that's gone already is fine. Returns
/// how many it deleted, and what it left and why.
pub async fn delete_partials(
    pool: &SqlitePool,
    id: i64,
    partials: &[String],
) -> anyhow::Result<(usize, Vec<String>)> {
    let roots: Vec<String> = sqlx::query_scalar("SELECT path FROM libraries")
        .fetch_all(pool)
        .await?;
    let mut sure = Vec::new();
    let mut left = Vec::new();
    for partial in partials {
        let path = PathBuf::from(partial);
        let in_a_library = roots
            .iter()
            .any(|root| path.parent().is_some_and(|p| p.starts_with(root)));
        if own_partial(&path, id) && in_a_library {
            sure.push(path);
        } else {
            left.push(format!("{partial}: not this download's part file"));
        }
    }
    let (deleted, mut not) = tokio::task::spawn_blocking(move || {
        let mut deleted = 0;
        let mut not = Vec::new();
        for path in sure {
            match std::fs::symlink_metadata(&path) {
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => not.push(format!("{}: {err}", path.display())),
                Ok(meta) if !meta.file_type().is_file() => {
                    not.push(format!("{}: not a regular file", path.display()));
                }
                Ok(_) => match std::fs::remove_file(&path) {
                    Ok(()) => deleted += 1,
                    Err(err) if err.kind() == ErrorKind::NotFound => {}
                    Err(err) => not.push(format!("{}: {err}", path.display())),
                },
            }
        }
        (deleted, not)
    })
    .await?;
    left.append(&mut not);
    Ok((deleted, left))
}
