//! The database: opening `melete.db` with its migrations applied, and small helpers every
//! module shares (the time now, spotting a duplicate, a transaction that writes, a busy
//! database).

use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use sqlx::SqlitePool;
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

/// Opens (creating if needed) `melete.db` in `data_dir` and applies pending migrations, after
/// copying the database into the backups folder; without that copy nothing is migrated.
pub async fn open(data_dir: &Path) -> anyhow::Result<SqlitePool> {
    open_with(data_dir, &sqlx::migrate!()).await
}

/// [`open`], with the migrations in `migrator`.
pub async fn open_with(data_dir: &Path, migrator: &Migrator) -> anyhow::Result<SqlitePool> {
    let path = data_dir.join("melete.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5))
        // The container's root filesystem is read-only, so SQLite has no temp folder.
        // Large transactions (a full library scan) fail without this.
        .pragma("temp_store", "memory");
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let before = crate::backup::before_migrating(&pool, data_dir, migrator)
        .await
        .context("backing up the database before migrating it; nothing was migrated")?;
    migrator.run(&pool).await.context("applying migrations")?;
    if let Some(copy) = before {
        tracing::info!(
            file = copy.file,
            bytes = copy.bytes,
            "backed up the database before migrating it"
        );
        crate::backup::record(&pool, crate::backup::Kind::BeforeMigrating, &Ok(copy)).await?;
    }
    Ok(pool)
}

/// The time now as the database keeps it: seconds since the Unix epoch. One place for it,
/// instead of a copy in every module.
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Milliseconds since the Unix epoch, for the Aoide protocol's times.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Whether a database error is a UNIQUE constraint refusing a duplicate.
pub fn unique_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.is_unique_violation())
}

/// Starts a transaction that writes: it takes the write lock as it begins (`BEGIN
/// IMMEDIATE`), waiting for it as long as the busy timeout allows. A plain `BEGIN` takes it
/// only at the first write, and one that has read by then is refused at once with "database is
/// locked" while another connection writes: SQLite can't let it wait, as its reads may be stale
/// by the time the lock is free.
pub async fn write(pool: &SqlitePool) -> sqlx::Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
    pool.begin_with("BEGIN IMMEDIATE").await
}

/// Whether a database error is SQLite saying the database is busy or locked: tried again, it
/// may go through.
pub fn busy(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db)
    if db.code().is_some_and(|code| {
        // SQLITE_BUSY and SQLITE_LOCKED, with their extended codes.
        code.parse::<i32>().is_ok_and(|code| matches!(code & 0xff, 5 | 6))
    }))
}

/// An error that may be the database being busy.
pub trait MaybeBusy {
    fn is_busy(&self) -> bool;
}

impl MaybeBusy for sqlx::Error {
    fn is_busy(&self) -> bool {
        busy(self)
    }
}

impl MaybeBusy for anyhow::Error {
    fn is_busy(&self) -> bool {
        self.chain()
            .any(|err| err.downcast_ref::<sqlx::Error>().is_some_and(busy))
    }
}

/// How many times [`retry_busy`] tries.
const TRIES: u32 = 3;

/// Runs `work` again, up to [`TRIES`] times in all, while it fails with the database busy, a
/// second apart then two: for background steps, so a burst of other writes doesn't cost a run.
pub async fn retry_busy<T, E, F, Fut>(what: &str, mut work: F) -> Result<T, E>
where
    E: MaybeBusy,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut tried = 1;
    loop {
        match work().await {
            Err(err) if err.is_busy() && tried < TRIES => {
                tracing::info!(what, tried, "the database was busy; trying again");
                tokio::time::sleep(Duration::from_secs(u64::from(tried))).await;
                tried += 1;
            }
            done => return done,
        }
    }
}

/// A migrated in-memory database, for tests. One connection, since each would get its own.
///
/// The migrations run once in each test program, and every test gets its own copy of what they
/// made: running all of them took most of each test's time.
#[cfg(test)]
pub async fn open_in_memory() -> SqlitePool {
    static MIGRATED: tokio::sync::OnceCell<Vec<u8>> = tokio::sync::OnceCell::const_new();
    let migrated = MIGRATED
        .get_or_init(async || {
            let pool = migrated_in_memory().await;
            let mut db = pool.acquire().await.expect("its only connection is free");
            let bytes = db.serialize(None).await.expect("it fits in memory twice");
            bytes.to_vec()
        })
        .await;
    let pool = empty_in_memory().await;
    let copy = migrated.as_slice().try_into().expect("it isn't empty");
    let mut db = pool.acquire().await.expect("its only connection is free");
    db.deserialize(None, copy, false)
        .await
        .expect("SQLite reads what it wrote");
    drop(db);
    pool
}

/// An empty in-memory database with every migration run on it.
#[cfg(test)]
async fn migrated_in_memory() -> SqlitePool {
    let pool = empty_in_memory().await;
    sqlx::migrate!()
        .run(&pool)
        .await
        .expect("the migrations apply cleanly to an empty database");
    pool
}

#[cfg(test)]
async fn empty_in_memory() -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true);
    SqlitePoolOptions::new()
        .max_connections(1)
        // Retiring the only connection would discard the schema and session
        // rows in a long playback test. The pool still closes with the test.
        // Cancelling a range request during the checkout ping would also
        // drop this connection and leave the next request an empty database.
        .test_before_acquire(false)
        .max_lifetime(None)
        .idle_timeout(None)
        .connect_with(options)
        .await
        .expect("an in-memory database needs no file, so it opens")
}

#[cfg(test)]
mod tests {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    #[tokio::test]
    async fn cancelling_a_seek_while_acquiring_the_test_database_keeps_its_tables() {
        let pool = super::open_in_memory().await;
        // Begin with the sole connection idle, as it is between range requests.
        pool.acquire().await.unwrap().return_to_pool().await;
        {
            let mut request = std::pin::pin!(pool.acquire());
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let _ = request.as_mut().poll(&mut cx);
            // A newer seek cancels the request at its first suspension point.
        }
        sqlx::query("SELECT 1 FROM tokens LIMIT 1")
            .execute(&pool)
            .await
            .unwrap();
    }

    /// An older Melete put back on a newer one's database would write to tables it doesn't know.
    #[tokio::test]
    async fn a_database_from_a_newer_version_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let pool = super::open(dir.path()).await.unwrap();
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (99990101, 'from a newer version', 1, x'00', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let err = format!("{:#}", super::open(dir.path()).await.unwrap_err());
        assert!(err.contains("99990101"), "{err}");
    }

    #[tokio::test]
    async fn long_running_tests_keep_their_only_in_memory_connection() {
        let pool = super::open_in_memory().await;
        assert_eq!(pool.options().get_max_lifetime(), None);
        assert_eq!(pool.options().get_idle_timeout(), None);
    }

    /// Every test's database is one the migrations made, and only its own.
    #[tokio::test]
    async fn each_test_gets_its_own_copy_of_a_migrated_database() {
        async fn holds(pool: &sqlx::SqlitePool) -> Vec<String> {
            let mut db = pool.acquire().await.unwrap();
            let tables: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT type, name, coalesce(sql, '') FROM sqlite_schema ORDER BY type, name",
            )
            .fetch_all(&mut *db)
            .await
            .unwrap();
            let mut held = Vec::new();
            for (kind, name, sql) in tables {
                // When each migration ran, and how long it took, differ.
                if kind == "table" && name != "_sqlx_migrations" {
                    let count = format!("SELECT count(*) FROM \"{name}\"");
                    let rows: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
                        .fetch_one(&mut *db)
                        .await
                        .unwrap();
                    held.push(format!("{name}: {rows} rows"));
                }
                held.push(sql);
            }
            for pragma in ["foreign_keys", "user_version", "page_size", "encoding"] {
                let set: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                    "SELECT CAST({pragma} AS TEXT) FROM pragma_{pragma}"
                )))
                .fetch_one(&mut *db)
                .await
                .unwrap();
                held.push(format!("{pragma} {set}"));
            }
            held
        }
        let one = super::open_in_memory().await;
        let fresh = holds(&super::migrated_in_memory().await).await;
        assert!(fresh.len() > 100 && fresh.contains(&"foreign_keys 1".to_owned()));
        assert_eq!(holds(&one).await, fresh);
        sqlx::query("CREATE TABLE only_here (id INTEGER)")
            .execute(&one)
            .await
            .unwrap();
        assert_eq!(holds(&super::open_in_memory().await).await, fresh);
    }

    /// The indexers rebuild (0020) keeps every row, and what other tables link to them.
    #[tokio::test]
    async fn rebuilding_indexers_keeps_what_links_to_them() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .in_memory(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let all = sqlx::migrate!();
        let before = Migrator {
            migrations: all
                .migrations
                .iter()
                .filter(|m| m.version < 20)
                .cloned()
                .collect(),
            ..Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, source_id, added_at)
             VALUES (5, 'Tracker', 'http://p/5/api', 'key', 1, '[2000]', '[\"q\"]', '[]', 'prowlarr', 5, 0);
             INSERT INTO wanted_movies (id, tmdb_id, title, monitored, source, added_at) VALUES (1, 1, 'X', 1, 'radarr', 0);
             INSERT INTO searches (id, wanted_movie_id, searched_at, indexers) VALUES (1, 1, 0, '[]');
             INSERT INTO release_decisions (search_id, indexer_id, title, accepted, decision)
             VALUES (1, 5, 'X.2024.1080p', 1, '{}');
             INSERT INTO rss_syncs (id, synced_at, indexers, new_releases, grabbed) VALUES (1, 0, '[]', 0, '[]');
             INSERT INTO rss_seen (indexer_id, release_key, seen_at) VALUES (5, 'k', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        all.run(&pool).await.unwrap();
        let kept: (Option<i64>, i64, String, String) = sqlx::query_as(
            "SELECT (SELECT indexer_id FROM release_decisions), (SELECT count(*) FROM rss_seen),
                    (SELECT kind FROM indexers WHERE id = 5), (SELECT api_key FROM indexers WHERE id = 5)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, (Some(5), 1, "torznab".into(), "key".into()));
        let on: bool = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(on, "foreign keys are back on");
        let broken: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(broken.is_empty());
        // Melete's own need no source id; Prowlarr's still do.
        sqlx::query(
            "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, kind, added_at)
             VALUES ('The Pirate Bay', 'https://apibay.org', '', 1, '[2000]', '[]', '[]', 'melete', 'apibay', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            sqlx::query("INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params, tv_search_params, source, added_at) VALUES ('x', 'u', '', 1, '[]', '[]', '[]', 'prowlarr', 0)")
                .execute(&pool)
                .await
                .is_err()
        );
    }

    /// Adding Uindex's kind (0021) rebuilds the table again, keeping each indexer's kind.
    #[tokio::test]
    async fn adding_uindex_keeps_kinds_and_links() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .in_memory(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let all = sqlx::migrate!();
        let before = Migrator {
            migrations: all
                .migrations
                .iter()
                .filter(|m| m.version < 21)
                .cloned()
                .collect(),
            ..Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, kind, added_at)
             VALUES (3, 'The Pirate Bay', 'https://apibay.org', '', 1, '[2000]', '[]', '[]', 'melete', 'apibay', 0);
             INSERT INTO rss_syncs (id, synced_at, indexers, new_releases, grabbed) VALUES (1, 0, '[]', 0, '[]');
             INSERT INTO rss_seen (indexer_id, release_key, seen_at) VALUES (3, 'k', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        all.run(&pool).await.unwrap();
        let kept: (String, i64) = sqlx::query_as(
            "SELECT (SELECT kind FROM indexers WHERE id = 3), (SELECT count(*) FROM rss_seen)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, ("apibay".into(), 1));
        let on: bool = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(on);
        sqlx::query(
            "INSERT INTO indexers (name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, kind, added_at)
             VALUES ('Uindex', 'https://uindex.org', '', 1, '[2000]', '[]', '[]', 'melete', 'uindex', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
    }

    /// Adding EBookBay's and the Internet Archive's kinds (0511) rebuilds it once more, keeping
    /// what an admin chose for each indexer and what points at them.
    #[tokio::test]
    async fn adding_book_indexers_keeps_choices_and_links() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .in_memory(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let all = sqlx::migrate!();
        let before = Migrator {
            migrations: all
                .migrations
                .iter()
                .filter(|m| m.version < 511)
                .cloned()
                .collect(),
            ..Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        // What isn't a table: indexes, and triggers by what they do, the ones a rebuild could lose.
        let made = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT type || ' '
                     || iif(type = 'trigger', substr(sql, instr(sql, 'BEFORE')), name)
                 FROM sqlite_master
                 WHERE tbl_name = 'indexers' AND type != 'table' ORDER BY 1",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let had = made().await;
        assert!(had.len() >= 3, "{had:?}");
        sqlx::query(
            "INSERT INTO indexers (id, name, url, api_key, enabled, categories, movie_search_params,
                 tv_search_params, source, kind, added_at, turned_off, renamed, proxy, tracker,
                 seed_ratio, seed_hours)
             VALUES (3, 'Mine', 'https://nyaa.si', 'k', 1, '[2000,5070,7030]', '[\"q\"]', '[]',
                 'melete', 'nyaa', 5, 1, 1, 1, 'private', 1.5, 48);
             INSERT INTO rss_seen (indexer_id, release_key, seen_at) VALUES (3, 'k', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        all.run(&pool).await.unwrap();
        let kept: (String, String, String, bool, bool, bool, String, f64, f64) = sqlx::query_as(
            "SELECT name, api_key, categories, turned_off, renamed, proxy, tracker, seed_ratio,
                 seed_hours FROM indexers WHERE id = 3 AND kind = 'nyaa' AND added_at = 5",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            kept,
            (
                "Mine".into(),
                "k".into(),
                "[2000,5070,7020,7030]".into(),
                true,
                true,
                true,
                "private".into(),
                1.5,
                48.0
            )
        );
        let (seen, on, broken): (i64, bool, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM rss_seen WHERE indexer_id = 3),
                 (SELECT foreign_keys FROM pragma_foreign_keys),
                 (SELECT count(*) FROM pragma_foreign_key_check)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((seen, on, broken), (1, true, 0));
        assert_eq!(made().await, had);
        for kind in ["ebookbay", "archive"] {
            sqlx::query(
                "INSERT INTO indexers (name, url, api_key, enabled, categories,
                     movie_search_params, tv_search_params, source, kind, added_at)
                 VALUES (?1, ?1, '', 1, '[7020]', '[]', '[]', 'melete', ?1, 0)",
            )
            .bind(kind)
            .execute(&pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn adding_music_keeps_libraries_and_everything_in_them() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .in_memory(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let all = sqlx::migrate!();
        let before = Migrator {
            migrations: all
                .migrations
                .iter()
                .filter(|m| m.version < 22)
                .cloned()
                .collect(),
            ..Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        // A movie with a file and a watcher's progress, all hanging off the library.
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path, scan_generation) VALUES (4, 'movies', 'movies', '/m', 7);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
                 VALUES (1, 4, 'Dune (2021)', 'Dune', 7);
             INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
                 first_seen_generation, seen_generation)
                 VALUES (1, 4, 'Dune (2021)/Dune.mkv', 1, 1, 1, 7, 7);
             INSERT INTO users (id, username, password_hash, is_admin, created_at)
                 VALUES (1, 'v', 'x', 1, 0);
             INSERT INTO playback_progress (user_id, file_id, position_seconds, updated_at)
                 VALUES (1, 1, 60, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        all.run(&pool).await.unwrap();
        let kept: (String, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT kind || scan_generation FROM libraries WHERE id = 4),
                 (SELECT count(*) FROM movies WHERE library_id = 4),
                 (SELECT count(*) FROM media_files WHERE library_id = 4),
                 (SELECT count(*) FROM playback_progress)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, ("movies7".into(), 1, 1, 1));
        let broken: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        let on: bool = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(on);
        sqlx::query("INSERT INTO libraries (name, kind, path) VALUES ('music', 'music', '/music')")
            .execute(&pool)
            .await
            .unwrap();
        // Rows can still only point at libraries that exist.
        let orphan = sqlx::query(
            "INSERT INTO movies (library_id, rel_path, parsed_title, seen_generation)
             VALUES (99, 'x', 'x', 1)",
        )
        .execute(&pool)
        .await;
        assert!(orphan.is_err());
    }

    /// Two connections to one file, as the server has.
    async fn two_connections() -> (tempfile::TempDir, sqlx::SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("t.db"))
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (n INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        (dir, pool)
    }

    /// A transaction that reads before it writes, begun with a plain BEGIN, is refused at once
    /// while another connection writes, busy timeout or not; begun with [`super::write`], it
    /// waits its turn and goes through.
    #[tokio::test]
    async fn a_write_transaction_waits_for_the_lock_rather_than_being_refused() {
        let (_dir, pool) = two_connections().await;
        let mut holding = super::write(&pool).await.unwrap();
        sqlx::query("INSERT INTO t (n) VALUES (1)")
            .execute(&mut *holding)
            .await
            .unwrap();

        let mut plain = pool.begin().await.unwrap();
        let _: i64 = sqlx::query_scalar("SELECT count(*) FROM t")
            .fetch_one(&mut *plain)
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let refused = sqlx::query("INSERT INTO t (n) VALUES (2)")
            .execute(&mut *plain)
            .await
            .unwrap_err();
        assert!(super::busy(&refused), "{refused}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "not waited for"
        );
        drop(plain);

        let second = pool.clone();
        let waiting = tokio::spawn(async move {
            let mut tx = super::write(&second).await.unwrap();
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM t")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
            sqlx::query("INSERT INTO t (n) VALUES (3)")
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            seen
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        holding.commit().await.unwrap();
        assert_eq!(
            waiting.await.unwrap(),
            1,
            "it read after the other's commit"
        );
    }

    /// A transaction begun with a plain BEGIN that reads, then writes while another connection
    /// holds the write lock: refused at once.
    async fn read_then_write(pool: &sqlx::SqlitePool) -> sqlx::Result<()> {
        let mut tx = pool.begin().await?;
        let _: i64 = sqlx::query_scalar("SELECT count(*) FROM t")
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO t (n) VALUES (9)")
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    #[tokio::test]
    async fn a_busy_step_is_tried_again_a_few_times_then_given_up() {
        let (_dir, pool) = two_connections().await;
        let tries = std::sync::atomic::AtomicU32::new(0);
        let step = || {
            tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            read_then_write(&pool)
        };
        // Busy for the first try only.
        let mut holding = super::write(&pool).await.unwrap();
        sqlx::query("INSERT INTO t (n) VALUES (1)")
            .execute(&mut *holding)
            .await
            .unwrap();
        let release = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            holding.commit().await.unwrap();
        };
        let (done, ()) = tokio::join!(super::retry_busy("a test", step), release);
        done.unwrap();
        assert_eq!(tries.swap(0, std::sync::atomic::Ordering::SeqCst), 2);
        // Busy throughout: given up after three tries, still busy.
        let mut holding = super::write(&pool).await.unwrap();
        sqlx::query("INSERT INTO t (n) VALUES (1)")
            .execute(&mut *holding)
            .await
            .unwrap();
        let given_up = super::retry_busy("a test", step).await.unwrap_err();
        assert!(super::busy(&given_up), "{given_up}");
        assert_eq!(
            tries.load(std::sync::atomic::Ordering::SeqCst),
            super::TRIES
        );
        holding.rollback().await.unwrap();
    }
}
