//! Setting aside the comic volumes a download already placed, when an admin says a held comic
//! download is the wrong one ("Wrong book"). Only the files this download put in the library are
//! moved, each only while it's still the very file placed there (the size, last change, inode
//! and device recorded when it was placed; a regular file, never a link) and inside a comics
//! library. Each goes to that library's trash as the "wrong file" one does (restorable, deleted
//! after 30 days); a file that fails any check is left where it is, and named. Volumes the
//! library had already are never touched: this download didn't place them.

use super::retiring::put_back;
use super::*;
use crate::library::health::{self, Settled};
use crate::transfer::{Identity, identity_of};

/// What setting a download's volumes aside did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VolumesSetAside {
    /// The trash entries made, one per volume moved.
    pub trashed: Vec<i64>,
    /// Each file left where it is, with why.
    pub left: Vec<String>,
}

/// A file the download recorded placing.
#[derive(sqlx::FromRow)]
struct Placed {
    path: String,
    #[sqlx(flatten)]
    stamp: Stamp,
}

/// What a file was when it was placed.
#[derive(sqlx::FromRow)]
pub(super) struct Stamp {
    size: i64,
    modified_ns: i64,
    inode: Option<i64>,
    device: Option<i64>,
}

impl From<Stamp> for Identity {
    fn from(stamp: Stamp) -> Self {
        Identity {
            size: stamp.size,
            modified_ns: stamp.modified_ns,
            inode: stamp.inode,
            device: stamp.device,
        }
    }
}

/// Another file that must be there, as a scan saw it, for one to be moved.
pub(super) struct Successor {
    /// Its path in the same library, its size and when it last changed.
    pub(super) rel: String,
    pub(super) size: i64,
    pub(super) modified: i64,
}

/// The comics library `path` is inside, with the path relative to it, when it's a plain path
/// there.
fn in_library(libraries: &[(i64, String)], path: &Path) -> Option<(i64, PathBuf, String)> {
    libraries.iter().find_map(|(id, root)| {
        let root = PathBuf::from(root);
        let rel = path.strip_prefix(&root).ok()?.to_str()?.to_owned();
        inside(&root, &rel)?;
        Some((*id, root, rel))
    })
}

/// Sets aside every volume comic download `download_id` placed that's still the file it placed,
/// to `.melete-trash/<download>/` at the top of its library, never over anything.
pub async fn set_aside_placed(
    pool: &SqlitePool,
    download_id: i64,
) -> anyhow::Result<VolumesSetAside> {
    let _one_at_a_time = TRASH_LOCK.lock().await;
    let placed: Vec<Placed> = sqlx::query_as(
        "SELECT p.path, p.size, p.modified_ns, p.inode, p.device FROM placed_files p
         JOIN downloads d ON d.id = p.download_id AND d.wanted_comic_id IS NOT NULL
         WHERE p.download_id = ? ORDER BY p.path",
    )
    .bind(download_id)
    .fetch_all(pool)
    .await?;
    let libraries: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, path FROM libraries WHERE kind = 'comics'")
            .fetch_all(pool)
            .await?;
    let mut done = VolumesSetAside::default();
    for file in placed {
        let path = PathBuf::from(&file.path);
        let shown = path
            .file_name()
            .map_or(file.path.clone(), |n| n.to_string_lossy().into_owned());
        let Some((library_id, root, rel)) = in_library(&libraries, &path) else {
            done.left
                .push(format!("{shown}: it isn't inside a comics library"));
            continue;
        };
        let recorded = file.stamp.into();
        match set_aside_one(pool, download_id, (library_id, &root), &rel, recorded, None).await? {
            Ok(id) => done.trashed.push(id),
            Err(why) => done.left.push(format!("{shown}: {why}")),
        }
    }
    Ok(done)
}

/// Moves one placed volume or chapter into the trash and records it; why not, when it wasn't.
/// With a `successor`, it's moved as what that replaced and only while the successor is there;
/// without one, as the wrong file.
pub(super) async fn set_aside_one(
    pool: &SqlitePool,
    download_id: i64,
    (library_id, root): (i64, &Path),
    rel: &str,
    recorded: Identity,
    successor: Option<Successor>,
) -> anyhow::Result<Result<i64, String>> {
    let trash_path = Path::new(TRASH)
        .join(download_id.to_string())
        .join(rel)
        .to_string_lossy()
        .into_owned();
    let (Some(from), Some(to)) = (inside(root, rel), inside(root, &trash_path)) else {
        return Ok(Err("its path isn't a plain one inside the library".into()));
    };
    let next = match &successor {
        Some(next) => match inside(root, &next.rel) {
            Some(path) => Some((path, next.size, next.modified)),
            None => return Ok(Err("what replaces it isn't inside the library".into())),
        },
        None => None,
    };
    let replaced_by = successor.map(|next| next.rel);
    let size = recorded.size;
    let (from_moved, to_moved) = (from.clone(), to.clone());
    let (pool_after, rel_after) = (pool.clone(), rel.to_owned());
    let settled = health::settle(
        &from.clone(),
        TRASH_LIMIT,
        move || {
            let there = next.is_none_or(|(path, size, modified)| {
                path != from && removing::as_scanned(&path, size, modified)
            });
            if !there {
                return Err("what replaces it isn't there as it was scanned".to_owned());
            }
            move_as_placed(&from, &to, &recorded)
        },
        move |moved| async move {
            if let Err(why) = moved {
                return Ok(Err(why));
            }
            let trashed = Trashed {
                library_id,
                rel: &rel_after,
                trash_path: &trash_path,
                size,
                download_id,
                replaced_by: replaced_by.as_deref(),
            };
            match record(&pool_after, &trashed).await {
                Ok(id) => Ok(Ok(id)),
                Err(err) => {
                    // Unrecorded, it would sit in the trash forever: put it back.
                    put_back(from_moved, to_moved, &err).await?;
                    Err(anyhow::Error::from(err))
                }
            }
        },
    )
    .await;
    Ok(match settled {
        Settled::Done(done) => done?,
        Settled::Refused(down) => Err(format!("{}: {}", down.saying(), down.why)),
        Settled::StillOut(down) => Err(format!(
            "moving it is taking long, and {}; it's set aside once the move finishes",
            down.saying()
        )),
    })
}

/// Moves the volume into the trash if it's still the very file placed: a regular file, never
/// a link, with the size, last change, inode and device recorded then; why not when it isn't.
/// Blocking.
fn move_as_placed(from: &Path, to: &Path, recorded: &Identity) -> Result<(), String> {
    if identity_of(from).as_ref() != Some(recorded) {
        return Err("it changed since it was placed, so it's left in place".to_owned());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("making the trash folder: {err}"))?;
    }
    crate::transfer::move_without_replacing(from, to)
}

/// A volume or chapter just moved into the trash.
struct Trashed<'a> {
    library_id: i64,
    rel: &'a str,
    trash_path: &'a str,
    size: i64,
    download_id: i64,
    /// The file that replaced it; None for the wrong file.
    replaced_by: Option<&'a str>,
}

/// Records the volume as trashed and gone from the library, in one transaction; the trash
/// entry's id.
async fn record(pool: &SqlitePool, trashed: &Trashed<'_>) -> sqlx::Result<i64> {
    let at = unix_now();
    let mut tx = crate::db::write(pool).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO trashed_files (library_id, rel_path, trash_path, size, download_id,
             replaced_by, trashed_at, reason)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(trashed.library_id)
    .bind(trashed.rel)
    .bind(trashed.trash_path)
    .bind(trashed.size)
    .bind(trashed.download_id)
    .bind(trashed.replaced_by.unwrap_or_default())
    .bind(at)
    .bind(if trashed.replaced_by.is_some() {
        "upgrade"
    } else {
        "wrong"
    })
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE book_editions SET missing_since = coalesce(missing_since, ?)
         WHERE library_id = ? AND rel_path = ?",
    )
    .bind(at)
    .bind(trashed.library_id)
    .bind(trashed.rel)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

#[cfg(test)]
mod tests;
