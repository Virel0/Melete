//! Many of a library's files gone at once. A library made of several disks joined into one folder
//! still answers when a disk drops out: its files are just not there, which looks the same as
//! someone having removed them, and taking them for removed would have the wanted ones downloaded
//! all over again. So they stay listed as they were, and an admin is told, until they've been gone
//! for [`BELIEVED_AFTER`].

use std::path::PathBuf;

use sqlx::SqliteConnection;

use super::{Library, odd, walk};

/// More files than this gone at once, and more than one in [`ONE_IN`] of the library's, isn't
/// believed at first.
const MANY: i64 = 50;
const ONE_IN: i64 = 20;
/// How long they have to be gone to count as removed: under a day, so the next day's scan at the
/// same hour believes it.
pub const BELIEVED_AFTER: i64 = 20 * 3600;

/// Whether the files a whole scan didn't see are kept for now, having vanished too many at once;
/// then the rows of `tables` it didn't see (the first of them the files') count as seen, so
/// nothing after this takes them for gone. Files it saw for the first time (`added`) are taken
/// off the count: renamed, as many appear as go. What's in a folder no scan of this library reads
/// any more isn't counted, nor kept.
pub(super) async fn keep(
    tx: &mut SqliteConnection,
    library: &Library,
    (generation, now): (i64, i64),
    tables: &[&str],
    added: usize,
) -> anyhow::Result<bool> {
    let Some(files) = tables.first() else {
        return Ok(false);
    };
    let apart = walk::within(&mut *tx, library).await?;
    let gone = unseen(&mut *tx, library, files, generation, &apart).await?;
    let all: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {files} WHERE library_id = ? AND missing_since IS NULL"
    )))
    .bind(library.id)
    .fetch_one(&mut *tx)
    .await?;
    let vanished = i64::try_from(gone.len())? - i64::try_from(added)?;
    let many = vanished > MANY && vanished * ONE_IN > all;
    let (since, before): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT vanished_since, vanished_files FROM libraries WHERE id = ?")
            .bind(library.id)
            .fetch_one(&mut *tx)
            .await?;
    // Many more gone than at the last scan is another disk, with a day of its own.
    let since = since
        .filter(|_| vanished <= before.unwrap_or_default() + MANY)
        .unwrap_or(now);
    let kept = many && now - since < BELIEVED_AFTER;
    sqlx::query("UPDATE libraries SET vanished_since = ?, vanished_files = ? WHERE id = ?")
        .bind(kept.then_some(since))
        .bind(kept.then_some(vanished))
        .bind(library.id)
        .execute(&mut *tx)
        .await?;
    if !kept {
        return Ok(false);
    }
    tracing::warn!(
        library = library.name,
        vanished,
        all,
        "many of a library's files are gone at once: kept listed for now, in case a disk is missing"
    );
    for table in tables {
        let ids = match table == files {
            true => gone.clone(),
            false => unseen(&mut *tx, library, table, generation, &apart).await?,
        };
        see(&mut *tx, table, &ids, generation).await?;
    }
    Ok(true)
}

/// In a scan of one title's folder: the files a whole scan kept ([`keep`]) stay so, with their
/// title, as something else of the title was only just brought in or changed.
pub(super) async fn keep_in(
    tx: &mut SqliteConnection,
    library: &Library,
    generation: i64,
    folder: &str,
) -> anyhow::Result<()> {
    let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM media_files
         WHERE library_id = ?1 AND seen_generation < ?2 AND missing_since IS NULL
           AND kept_generation = seen_generation AND {} AND {REPLACED}
           AND EXISTS (SELECT 1 FROM libraries
                       WHERE id = ?1 AND vanished_since IS NOT NULL)",
        walk::in_scope("rel_path", 3)
    )))
    .bind(library.id)
    .bind(generation)
    .bind(folder)
    .fetch_all(&mut *tx)
    .await?;
    if ids.is_empty() {
        return Ok(());
    }
    see(&mut *tx, "media_files", &ids, generation).await?;
    for (table, column) in [("movies", "movie_id"), ("series", "series_id")] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET seen_generation = ?1 WHERE missing_since IS NULL AND id IN
                 (SELECT {column} FROM media_files WHERE id IN (SELECT value FROM json_each(?2)))"
        )))
        .bind(generation)
        .bind(serde_json::to_string(&ids)?)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// A video whose movie or episode has no file this scan (`?2`) saw for the first time: one that
/// has was renamed or replaced, and its row makes way.
const REPLACED: &str = "NOT EXISTS (SELECT 1 FROM media_files n
         WHERE n.movie_id = media_files.movie_id AND n.first_seen_generation = ?2)
     AND NOT EXISTS (SELECT 1 FROM media_files n
         WHERE n.series_id = media_files.series_id AND n.season = media_files.season
           AND n.episode = media_files.episode AND n.first_seen_generation = ?2)";

/// The rows of `table` a whole scan didn't see, by id, but for those it couldn't have (in another
/// library's folder, `apart`, or a file server's own) and videos it saw under another name.
async fn unseen(
    tx: &mut SqliteConnection,
    library: &Library,
    table: &str,
    generation: i64,
    apart: &[PathBuf],
) -> anyhow::Result<Vec<i64>> {
    let not_replaced = match table {
        "media_files" => REPLACED,
        _ => "TRUE",
    };
    let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, rel_path FROM {table}
         WHERE library_id = ?1 AND seen_generation < ?2 AND missing_since IS NULL
           AND {not_replaced}"
    )))
    .bind(library.id)
    .bind(generation)
    .fetch_all(&mut *tx)
    .await?;
    let left_out = |rel_path: &str| {
        let path = library.path.join(rel_path);
        rel_path.split('/').any(odd::set_apart) || apart.iter().any(|a| path.starts_with(a))
    };
    Ok(rows
        .into_iter()
        .filter(|(_, rel_path)| !left_out(rel_path))
        .map(|(id, _)| id)
        .collect())
}

/// Counts the rows `ids` of `table` as seen by the scan `generation`; files, as kept by it.
async fn see(
    tx: &mut SqliteConnection,
    table: &str,
    ids: &[i64],
    generation: i64,
) -> anyhow::Result<()> {
    let kept = match table {
        "media_files" => ", kept_generation = ?1",
        _ => "",
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table} SET seen_generation = ?1{kept}
         WHERE id IN (SELECT value FROM json_each(?2))"
    )))
    .bind(generation)
    .bind(serde_json::to_string(ids)?)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::library::{Library, LibraryConfig, LibraryKind, scan, sync_config};

    fn film(root: &Path, disk: &str, n: usize) {
        let dir = root.join(format!("{disk} {n} (2020)"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("film.mkv"), b"video").unwrap();
    }

    fn drop_films(root: &Path, disk: &str) {
        for entry in std::fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(disk)
            {
                std::fs::remove_dir_all(path).unwrap();
            }
        }
    }

    async fn missing(pool: &sqlx::SqlitePool) -> (i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM media_files WHERE missing_since IS NOT NULL),
                    (SELECT count(*) FROM movies WHERE missing_since IS NOT NULL)",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn library(root: &Path, second: usize) -> (sqlx::SqlitePool, Library) {
        for n in 0..100 {
            film(root, "First", n);
        }
        for n in 0..second {
            film(root, "Second", n);
        }
        let pool = crate::db::open_in_memory().await;
        let config = LibraryConfig {
            name: "movies".into(),
            kind: LibraryKind::Movies,
            path: root.to_owned(),
        };
        let library = sync_config(&pool, &[config]).await.unwrap().remove(0);
        scan(&pool, &library).await.unwrap();
        (pool, library)
    }

    async fn findings(pool: &sqlx::SqlitePool) -> Vec<i64> {
        let health = crate::admin_health::check(pool).await.unwrap();
        health
            .areas
            .iter()
            .flat_map(|a| &a.findings)
            .filter(|f| f.code == "files_vanished")
            .map(|f| f.count)
            .collect()
    }

    #[tokio::test]
    async fn a_disk_missing_from_a_pool_isnt_taken_for_its_files_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (pool, library) = library(dir.path(), 60).await;
        drop_films(dir.path(), "Second");
        for _ in 0..2 {
            assert_eq!(scan(&pool, &library).await.unwrap().newly_missing, 0);
        }
        assert_eq!(missing(&pool).await, (0, 0));
        assert_eq!(findings(&pool).await, [60]);
        // The disk is back.
        for n in 0..60 {
            film(dir.path(), "Second", n);
        }
        scan(&pool, &library).await.unwrap();
        assert!(findings(&pool).await.is_empty());
        // Gone for a day: it's believed.
        drop_films(dir.path(), "Second");
        scan(&pool, &library).await.unwrap();
        assert_eq!(missing(&pool).await, (0, 0), "counted from now on");
        sqlx::query("UPDATE libraries SET vanished_since = vanished_since - ?")
            .bind(BELIEVED_AFTER)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(scan(&pool, &library).await.unwrap().newly_missing, 60);
        assert_eq!(missing(&pool).await, (60, 60));
        assert!(findings(&pool).await.is_empty());
    }

    #[tokio::test]
    async fn a_few_files_removed_or_many_renamed_are_believed_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (pool, library) = library(dir.path(), 40).await;
        drop_films(dir.path(), "Second");
        assert_eq!(scan(&pool, &library).await.unwrap().newly_missing, 40);
        // Every file renamed in its folder.
        for n in 0..100 {
            let film = dir.path().join(format!("First {n} (2020)"));
            std::fs::rename(film.join("film.mkv"), film.join("renamed.mkv")).unwrap();
        }
        assert_eq!(scan(&pool, &library).await.unwrap().newly_missing, 100);
        assert!(findings(&pool).await.is_empty());
    }

    /// The present files of a library's titles whose path has `like` in it.
    async fn listed(pool: &sqlx::SqlitePool, like: &str) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT rel_path FROM media_files
             WHERE missing_since IS NULL AND rel_path LIKE ? ORDER BY rel_path",
        )
        .bind(like)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn what_happens_meanwhile_to_other_titles_goes_on_as_ever() {
        let dir = tempfile::tempdir().unwrap();
        let (pool, library) = library(dir.path(), 60).await;
        // A second version of one of the films, on the disk that stays.
        std::fs::write(dir.path().join("Second 7 (2020)/other.mkv"), b"video").unwrap();
        scan(&pool, &library).await.unwrap();
        let progress = "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched,
                 play_count, updated_at)
             SELECT 1, id, 0, 1, 1, 0 FROM media_files WHERE rel_path LIKE 'First 1 %'";
        crate::auth::testing::user(&pool, "alice", false).await;
        sqlx::query(progress).execute(&pool).await.unwrap();
        drop_films(dir.path(), "Second");
        film(dir.path(), "Second", 7);
        std::fs::remove_file(dir.path().join("Second 7 (2020)/film.mkv")).unwrap();
        std::fs::write(dir.path().join("Second 7 (2020)/other.mkv"), b"video").unwrap();
        let first = dir.path().join("First 1 (2020)");
        std::fs::rename(first.join("film.mkv"), first.join("renamed.mkv")).unwrap();

        scan(&pool, &library).await.unwrap();
        assert_eq!(
            listed(&pool, "First 1 %").await,
            ["First 1 (2020)/renamed.mkv"]
        );
        let watched: String = sqlx::query_scalar(
            "SELECT f.rel_path FROM playback_progress p JOIN media_files f ON f.id = p.file_id
             WHERE f.missing_since IS NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(watched, "First 1 (2020)/renamed.mkv", "carried over");

        // Something brought in beside a file kept: that title's folder is scanned alone.
        std::fs::write(dir.path().join("Second 7 (2020)/new.srt"), b"").unwrap();
        crate::library::scan_folder(&pool, &library, "Second 7 (2020)")
            .await
            .unwrap();
        let both = ["Second 7 (2020)/film.mkv", "Second 7 (2020)/other.mkv"];
        assert_eq!(listed(&pool, "Second 7 %").await, both);
        crate::library::scan_folder(&pool, &library, "Second 8 (2020)")
            .await
            .unwrap();
        assert_eq!(
            listed(&pool, "Second 8 %").await.len(),
            1,
            "its folder is gone too"
        );
        // One that was there at that scan and has gone since is believed.
        std::fs::remove_file(dir.path().join("Second 7 (2020)/other.mkv")).unwrap();
        crate::library::scan_folder(&pool, &library, "Second 7 (2020)")
            .await
            .unwrap();
        assert_eq!(listed(&pool, "Second 7 %").await, both[..1]);
    }

    #[tokio::test]
    async fn a_second_disk_gone_has_a_day_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (pool, library) = library(dir.path(), 60).await;
        for n in 0..60 {
            film(dir.path(), "Third", n);
        }
        scan(&pool, &library).await.unwrap();
        drop_films(dir.path(), "Second");
        scan(&pool, &library).await.unwrap();
        sqlx::query("UPDATE libraries SET vanished_since = vanished_since - ?")
            .bind(BELIEVED_AFTER)
            .execute(&pool)
            .await
            .unwrap();
        drop_films(dir.path(), "Third");
        scan(&pool, &library).await.unwrap();
        assert_eq!(missing(&pool).await, (0, 0));
        assert_eq!(findings(&pool).await, [120]);
    }

    #[tokio::test]
    async fn files_given_to_a_library_inside_this_one_go_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (pool, films) = library(dir.path(), 0).await;
        let old = dir.path().join("Old");
        for n in 0..60 {
            film(&old, "Second", n);
        }
        scan(&pool, &films).await.unwrap();
        let config = |name: &str, path: &Path| LibraryConfig {
            name: name.into(),
            kind: LibraryKind::Movies,
            path: path.to_owned(),
        };
        let configs = [config("movies", dir.path()), config("old", &old)];
        sync_config(&pool, &configs).await.unwrap();
        assert_eq!(scan(&pool, &films).await.unwrap().newly_missing, 60);
        assert!(findings(&pool).await.is_empty());
    }
}
