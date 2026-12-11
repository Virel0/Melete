//! Leftovers in Melete's own folder on the download server: how recently anything in one
//! changed, and removing one. Links are never followed: a link is looked at and removed as
//! itself, so nothing outside the folder is reached through one.

use super::*;

/// The most entries looked at under one leftover; past it, it counts as changed just now, so
/// it's kept.
const MAX_ENTRIES: usize = 10_000;
/// The deepest folder looked into; deeper, the same.
const MAX_DEPTH: usize = 32;

/// Whether a name from a folder's listing is a plain name: not empty, "." or "..", and with no
/// "/" that could lead out of the folder.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
}

/// Something under a leftover: its path, whether it's a folder (not a link to one), and when
/// it last changed.
struct Entry {
    path: String,
    folder: bool,
    changed: Option<u32>,
}

fn sftp(err: russh_sftp::client::error::Error) -> Error {
    Error::Sftp(err.to_string())
}

impl Connection {
    /// Whether `folder` is a folder in its own right, as SFTP sees it: not a link, and its real
    /// path is itself, so nothing reached through it lies elsewhere.
    pub async fn own_folder(&self, folder: &str) -> Result<bool, Error> {
        let metadata = self.sftp.symlink_metadata(folder).await.map_err(sftp)?;
        if !metadata.file_type().is_dir() {
            return Ok(false);
        }
        let real = self.sftp.canonicalize(folder).await.map_err(sftp)?;
        Ok(real.trim_end_matches('/') == folder.trim_end_matches('/'))
    }

    /// The plain names in `folder` (see [`plain_name`]).
    pub async fn names(&self, folder: &str) -> Result<Vec<String>, Error> {
        let entries = self.sftp.read_dir(folder).await.map_err(sftp)?;
        Ok(entries
            .map(|entry| entry.file_name())
            .filter(|name| plain_name(name))
            .collect())
    }

    /// Everything at `path`, it first, each folder before what's in it, links as themselves;
    /// None when there's too much or it's too deep to look at all of it.
    async fn walk(&self, path: &str) -> Result<Option<Vec<Entry>>, Error> {
        let mut found = Vec::new();
        let mut next = vec![(path.to_owned(), 0)];
        while let Some((path, depth)) = next.pop() {
            if found.len() >= MAX_ENTRIES || depth > MAX_DEPTH {
                return Ok(None);
            }
            let metadata = self.sftp.symlink_metadata(&path).await.map_err(sftp)?;
            let folder = metadata.file_type().is_dir();
            if folder {
                for name in self.names(&path).await? {
                    next.push((format!("{path}/{name}"), depth + 1));
                }
            }
            found.push(Entry {
                path,
                folder,
                changed: metadata.mtime,
            });
        }
        Ok(Some(found))
    }

    /// When anything at `path` last changed, in Unix seconds: it, and for a folder everything
    /// in it, links counted as themselves. None when that can't all be looked at (too much, too
    /// deep, or a time not given), so it's taken as changed just now.
    pub async fn last_changed(&self, path: &str) -> Result<Option<i64>, Error> {
        let Some(entries) = self.walk(path).await? else {
            return Ok(None);
        };
        Ok(entries
            .iter()
            .map(|e| e.changed.map(i64::from))
            .try_fold(0, |newest, changed| changed.map(|c| newest.max(c))))
    }

    /// Removes `path`, and for a folder everything in it, links as themselves, when nothing in
    /// it changed at or after `before` (Unix seconds); returns whether it went. What's in a
    /// folder goes before the folder, and a folder something new appeared in stays.
    pub async fn remove_unchanged(&self, path: &str, before: i64) -> Result<bool, Error> {
        let Some(entries) = self.walk(path).await? else {
            return Ok(false);
        };
        if !entries
            .iter()
            .all(|e| e.changed.is_some_and(|c| i64::from(c) < before))
        {
            return Ok(false);
        }
        for entry in entries.iter().rev() {
            if entry.folder {
                self.sftp.remove_dir(&entry.path).await.map_err(sftp)?;
            } else {
                self.sftp.remove_file(&entry.path).await.map_err(sftp)?;
            }
        }
        Ok(true)
    }
}
