//! The same file kept twice, for the report of files that don't look right ([`super::odd`]).
//! Only files of the same size are compared, first by a little of their beginning, middle and
//! end; those that match are read whole, a piece at a time, resting as long as it reads and
//! waiting for viewers. What was read is kept, so an unchanged file is read once.
//!
//! One copy is never listed, and the others say where it is: every file listed could go and
//! the library would still have what's in it.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use super::health::{self, Down};
use super::odd::{Kind, Other, Stray, replace};
use crate::jobs::pace::Pace;

/// The task's name.
pub const TASK: &str = "same-files";
/// Smaller files aren't compared.
const LEAST: i64 = 64 * 1024;
/// How much of the beginning, the middle and the end is compared first.
const SAMPLE: u64 = 64 * 1024;
/// How much is read at once, and how long that may take.
const PIECE: u64 = 64 << 20;
const PIECE_LIMIT: Duration = Duration::from_secs(120);

type Hash = [u8; 32];

/// A file of the library another one has the size of.
#[derive(Debug, Clone, sqlx::FromRow)]
struct Candidate {
    library_id: i64,
    library: String,
    root: String,
    rel_path: String,
    size: i64,
    modified_at: i64,
    /// Its SHA-256 from when it was read whole, if it hasn't changed since.
    known: Option<Vec<u8>>,
}

impl Candidate {
    fn path(&self) -> PathBuf {
        Path::new(&self.root).join(&self.rel_path)
    }
}

/// What a check found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Files read whole.
    pub read: usize,
    /// Files that are the same as another.
    pub same: usize,
}

/// Compares the libraries' files and notes those kept twice, in place of what was noted before.
/// None when a library stopped answering, which leaves what was noted.
pub async fn check(pool: &SqlitePool) -> anyhow::Result<Option<Report>> {
    let candidates = candidates(pool).await?;
    forget_others(pool, &candidates).await?;
    let mut report = Report::default();
    let Ok(alike) = alike(candidates).await else {
        return Ok(None);
    };
    let unread = alike.iter().flatten().filter(|c| c.known.is_none()).count();
    let pace = Pace::start(TASK, "reading files that look the same", unread);
    let mut found: HashMap<i64, Vec<Stray>> = HashMap::new();
    for group in alike {
        // The first of each content stays unlisted.
        let mut kept: HashMap<Hash, Candidate> = HashMap::new();
        for file in group {
            let hash = match file.known.as_deref().and_then(|h| h.try_into().ok()) {
                Some(hash) => hash,
                None => {
                    let _item = pace.item();
                    let Ok(read) = read_whole(&file).await else {
                        return Ok(None);
                    };
                    let Some(hash) = read else { continue };
                    remember(pool, &file, hash).await?;
                    report.read += 1;
                    hash
                }
            };
            match kept.get(&hash) {
                Some(other) => found
                    .entry(file.library_id)
                    .or_default()
                    .push(same_as(&file, other)),
                None => {
                    kept.insert(hash, file);
                }
            }
        }
    }
    pace.finish();
    report.same = found.values().map(Vec::len).sum();
    let libraries: Vec<i64> = sqlx::query_scalar("SELECT id FROM libraries")
        .fetch_all(pool)
        .await?;
    for id in libraries {
        let strays = found.remove(&id).unwrap_or_default();
        crate::db::retry_busy("noting files kept twice", || {
            replace(pool, id, &strays, "('same_twice')")
        })
        .await?;
    }
    Ok(Some(report))
}

/// The libraries' files with the size of another, by size and then the oldest first. One that's
/// in the report for something else stays out of this.
async fn candidates(pool: &SqlitePool) -> sqlx::Result<Vec<Candidate>> {
    sqlx::query_as(
        "WITH files AS (
             SELECT 0 AS part, id, library_id, rel_path, size, modified_at FROM media_files
             WHERE missing_since IS NULL
             UNION ALL
             SELECT 1, id, library_id, rel_path, size, modified_at FROM music_tracks
             WHERE missing_since IS NULL
             UNION ALL
             SELECT 2, id, library_id, rel_path, size, modified_at FROM book_editions
             WHERE missing_since IS NULL
         ), plain AS (
             SELECT f.* FROM files f WHERE f.size >= ? AND NOT EXISTS (
                 SELECT 1 FROM library_findings o WHERE o.library_id = f.library_id
                     AND o.rel_path = f.rel_path AND o.kind <> 'same_twice')
         )
         SELECT p.library_id, l.name AS library, l.path AS root, p.rel_path, p.size,
             p.modified_at, h.sha256 AS known
         FROM plain p JOIN libraries l ON l.id = p.library_id
         LEFT JOIN file_hashes h ON h.library_id = p.library_id AND h.rel_path = p.rel_path
             AND h.size = p.size AND h.modified_at = p.modified_at
         WHERE p.size IN (SELECT size FROM plain GROUP BY size HAVING count(*) > 1)
         ORDER BY p.size, p.part, p.id",
    )
    .bind(LEAST)
    .fetch_all(pool)
    .await
}

/// Forgets what was read of files that are gone, changed, or no longer have a match in size.
async fn forget_others(pool: &SqlitePool, now: &[Candidate]) -> sqlx::Result<()> {
    let known: HashSet<(i64, &str)> = now
        .iter()
        .filter(|c| c.known.is_some())
        .map(|c| (c.library_id, c.rel_path.as_str()))
        .collect();
    let kept: Vec<(i64, String)> = sqlx::query_as("SELECT library_id, rel_path FROM file_hashes")
        .fetch_all(pool)
        .await?;
    for (library_id, rel_path) in kept {
        if !known.contains(&(library_id, rel_path.as_str())) {
            sqlx::query("DELETE FROM file_hashes WHERE library_id = ? AND rel_path = ?")
                .bind(library_id)
                .bind(rel_path)
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

/// The candidates that match in size and samples, together; a file under two names (a hard
/// link, or a share mounted twice) counts once, as it takes its space once.
async fn alike(candidates: Vec<Candidate>) -> Result<Vec<Vec<Candidate>>, Down> {
    let mut groups: Vec<Vec<Candidate>> = Vec::new();
    let mut by_sample: HashMap<(i64, Hash), usize> = HashMap::new();
    let mut files = HashSet::new();
    for file in candidates {
        let (path, size, modified) = (file.path(), file.size, file.modified_at);
        let at = path.clone();
        let sampled =
            health::within(&path, health::LIMIT, move || sample(&at, size, modified)).await?;
        // Gone or changed since the scan: the next one's to say.
        let Ok(Some((id, sample))) = sampled else {
            continue;
        };
        if !files.insert(id) {
            continue;
        }
        let group = *by_sample.entry((size, sample)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(file);
    }
    groups.retain(|group| group.len() > 1);
    Ok(groups)
}

/// Whether an open file is still the regular file a scan saw.
pub(super) fn unchanged(meta: &std::fs::Metadata, size: i64, modified: i64) -> bool {
    meta.is_file() && meta.len() as i64 == size && meta.mtime() == modified
}

/// Adds at most `most` bytes from where the file is to the hash, and says how many it was.
fn add(hash: &mut Sha256, file: &mut std::fs::File, most: u64) -> io::Result<u64> {
    let mut buffer = vec![0; SAMPLE as usize];
    let mut from = file.take(most);
    let mut added = 0;
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(added),
            Ok(read) => {
                hash.update(&buffer[..read]);
                added += read as u64;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

/// Which file it is: its number on its disk and when that was last written to, to the nanosecond.
/// Not which disk, as a share mounted twice has two for the same file.
type FileId = (u64, i64, i64);

/// Which file it is, and a hash of its beginning, middle and end; None when it isn't the file
/// the scan saw. Blocking.
fn sample(path: &Path, size: i64, modified: i64) -> io::Result<Option<(FileId, Hash)>> {
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    if !unchanged(&meta, size, modified) {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let last = meta.len().saturating_sub(SAMPLE);
    for from in [0, last / 2, last] {
        file.seek(SeekFrom::Start(from))?;
        add(&mut hash, &mut file, SAMPLE)?;
    }
    let id = (meta.ino(), meta.ctime(), meta.ctime_nsec());
    Ok(Some((id, hash.finalize().into())))
}

/// A file's SHA-256, read a piece at a time; None when it can't be read, or changed meanwhile.
async fn read_whole(file: &Candidate) -> Result<Option<Hash>, Down> {
    let path = file.path();
    let at = path.clone();
    let opened = health::within(&path, health::LIMIT, move || std::fs::File::open(at)).await?;
    let Ok(mut open) = opened else {
        return Ok(None);
    };
    let mut hash = Sha256::new();
    loop {
        crate::transcode::after_viewers().await;
        let began = tokio::time::Instant::now();
        let piece = health::within(&path, PIECE_LIMIT, move || {
            let read = add(&mut hash, &mut open, PIECE)?;
            Ok::<_, io::Error>((open, hash, read))
        })
        .await?;
        let Ok((back, so_far, read)) = piece else {
            return Ok(None);
        };
        (open, hash) = (back, so_far);
        if read < PIECE {
            break;
        }
        // Half the disk's time at most, so what's being played has the rest.
        tokio::time::sleep(began.elapsed()).await;
    }
    let (size, modified) = (file.size, file.modified_at);
    let still = health::within(&path, health::LIMIT, move || {
        open.metadata().is_ok_and(|m| unchanged(&m, size, modified))
    })
    .await?;
    Ok(still.then(|| hash.finalize().into()))
}

async fn remember(pool: &SqlitePool, file: &Candidate, hash: Hash) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO file_hashes (library_id, rel_path, size, modified_at, sha256)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (library_id, rel_path) DO UPDATE SET size = excluded.size,
             modified_at = excluded.modified_at, sha256 = excluded.sha256",
    )
    .bind(file.library_id)
    .bind(&file.rel_path)
    .bind(file.size)
    .bind(file.modified_at)
    .bind(hash.as_slice())
    .execute(pool)
    .await?;
    Ok(())
}

/// `file` as it's listed, being the same as `other`.
fn same_as(file: &Candidate, other: &Candidate) -> Stray {
    let name = file.rel_path.rsplit('/').next().unwrap_or(&file.rel_path);
    let elsewhere = if file.library_id == other.library_id {
        String::new()
    } else {
        format!(" in the {} library", other.library)
    };
    Stray {
        rel_path: file.rel_path.clone(),
        kind: Kind::SameTwice,
        why: format!("{name} is the same file as {}{elsewhere}", other.rel_path),
        size: file.size,
        modified: Some(file.modified_at),
        other: Some(Other {
            library_id: other.library_id,
            rel_path: other.rel_path.clone(),
            modified: other.modified_at,
        }),
    }
}

#[cfg(test)]
mod tests;
