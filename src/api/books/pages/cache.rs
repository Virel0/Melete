//! The comics pages cache, in Melete's own data: kept to [`MOST_CACHED`] bytes, oldest pages
//! first, and an edition's pages go when it does.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::{Duration, Instant, SystemTime};

use super::Pages;

/// Most the pages cache holds, in bytes: past it, the oldest pages are removed until it holds
/// [`CACHE_KEPT`] of this.
const MOST_CACHED: u64 = 2 << 30;
const CACHE_KEPT: (u64, u64) = (9, 10);
/// How often the cache is tidied even when it isn't full, so pages of editions gone go too.
const TIDY_EVERY: Duration = Duration::from_secs(60 * 60);

/// What the pages cache holds, as far as Melete knows.
#[derive(Debug, Default)]
pub struct Tally {
    /// Its size in bytes, once counted since Melete started.
    bytes: Option<u64>,
    /// When it was last tidied.
    tidied: Option<Instant>,
    /// Whether it's being tidied now.
    tidying: bool,
}

/// Removes the edition's cached pages made from an older copy of its file.
pub(super) async fn forget_older(edition_cache: &Path, stamp: &str) {
    let Ok(mut entries) = tokio::fs::read_dir(edition_cache).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if entry.file_name() != stamp {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        }
    }
}

/// Counts `bytes` just cached, and tidies the cache in the background when it's past
/// [`MOST_CACHED`], hasn't been counted since Melete started, or wasn't tidied in the last
/// [`TIDY_EVERY`].
pub(super) fn note_cached(state: &Pages, bytes: u64) {
    {
        let mut tally = state.tally.lock().unwrap_or_else(PoisonError::into_inner);
        tally.bytes = tally.bytes.map(|b| b.saturating_add(bytes));
        let due = tally.bytes.is_none_or(|b| b > MOST_CACHED)
            || tally.tidied.is_none_or(|t| t.elapsed() > TIDY_EVERY);
        if !due || tally.tidying {
            return;
        }
        tally.tidying = true;
    }
    // A task of its own, so a request that's dropped can't leave it half done.
    let state = state.clone();
    tokio::spawn(async move {
        // Pages of editions no longer there go; when the list can't be read, none do.
        let live: Option<HashSet<i64>> =
            sqlx::query_scalar("SELECT id FROM book_editions WHERE missing_since IS NULL")
                .fetch_all(&state.pool)
                .await
                .ok()
                .map(|ids| ids.into_iter().collect());
        let cache = state.cache.clone();
        let left = tokio::task::spawn_blocking(move || tidy(&cache, live.as_ref(), MOST_CACHED))
            .await
            .ok();
        let mut tally = state.tally.lock().unwrap_or_else(PoisonError::into_inner);
        tally.bytes = left;
        tally.tidied = Some(Instant::now());
        tally.tidying = false;
    });
}

/// Tidies the pages cache at `cache`: removes the folders of editions not in `live`, then, when
/// it holds more than `most` bytes, its oldest files until it holds [`CACHE_KEPT`] of that.
/// Returns how many bytes it holds.
fn tidy(cache: &Path, live: Option<&HashSet<i64>>, most: u64) -> u64 {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return 0;
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let gone = match (live, entry.file_name().to_str().map(str::parse::<i64>)) {
            (Some(live), Some(Ok(id))) => !live.contains(&id),
            _ => false,
        };
        if gone {
            let _ = std::fs::remove_dir_all(entry.path());
        } else {
            files_in(&entry.path(), &mut files);
        }
    }
    let mut total: u64 = files.iter().map(|(_, _, len)| len).sum();
    if total > most {
        let keep = most / CACHE_KEPT.1 * CACHE_KEPT.0;
        files.sort_by_key(|(modified, _, _)| *modified);
        for (_, path, len) in files {
            if total <= keep {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
                // Its folder goes once it's empty.
                if let Some(parent) = path.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
        }
    }
    total
}

/// Every file under `path` (or `path` itself, when it's a file): when it was written, where it
/// is, its size.
fn files_in(path: &Path, files: &mut Vec<(SystemTime, PathBuf, u64)>) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            files_in(&entry.path(), files);
        }
    } else if metadata.is_file() {
        let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((modified, path.to_path_buf(), metadata.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_drops_gone_editions_then_its_oldest_pages() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path();
        let write = |path: &str, len: usize, age: u64| {
            let path = cache.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![0; len]).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
        };
        write("1/10-1/anyx1800/p000.jpg", 400, 50);
        write("1/10-1/anyx1800/p001.jpg", 400, 40);
        write("1/10-1/anyx1800/p002.jpg", 400, 10);
        write("1/10-1/p003.jpg.broken", 0, 60);
        write("2/10-1/anyx1800/p000.jpg", 400, 5);
        write("3/10-1/anyx1800/p000.jpg", 400, 1);
        let live: HashSet<i64> = [1, 3].into();
        // Edition 2 is gone; under the cap, nothing else goes.
        assert_eq!(tidy(cache, Some(&live), 10_000), 1600);
        assert!(!cache.join("2").exists());
        // Past the cap, the oldest go until it holds nine tenths of it.
        assert_eq!(tidy(cache, Some(&live), 1000), 800);
        assert!(!cache.join("1/10-1/anyx1800/p000.jpg").exists());
        assert!(!cache.join("1/10-1/anyx1800/p001.jpg").exists());
        assert!(cache.join("1/10-1/anyx1800/p002.jpg").exists());
        assert!(cache.join("3/10-1/anyx1800/p000.jpg").exists());
        // When which editions are there isn't known, none of their folders go.
        assert_eq!(tidy(cache, None, 10_000), 800);
        assert!(cache.join("1").exists() && cache.join("3").exists());
    }
}
