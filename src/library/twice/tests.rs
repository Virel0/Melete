use super::*;
use crate::library::{LibraryConfig, LibraryKind, scan, sync_config};

struct Home {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

/// More than a sample at each end and in the middle, the same for the same `seed`.
fn video(seed: u8) -> Vec<u8> {
    (0..400_000u32)
        .map(|i| (i % 251) as u8 ^ (i >> 9) as u8 ^ seed)
        .collect()
}

impl Home {
    async fn new() -> Self {
        Self {
            pool: crate::db::open_in_memory().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn write(&self, rel: &str, contents: &[u8]) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// Scans a films and a shows library, of `films/` and `shows/` those there are.
    async fn scan(&self) {
        let configs = [
            ("films", LibraryKind::Movies),
            ("shows", LibraryKind::Shows),
        ]
        .map(|(name, kind)| LibraryConfig {
            name: name.into(),
            kind,
            path: self.dir.path().join(name),
        });
        let there: Vec<_> = configs.into_iter().filter(|c| c.path.exists()).collect();
        for library in sync_config(&self.pool, &there).await.unwrap() {
            scan(&self.pool, &library).await.unwrap();
        }
    }

    async fn check(&self) -> Report {
        check(&self.pool).await.unwrap().unwrap()
    }

    /// What's listed as kept twice: its path and why.
    async fn listed(&self) -> Vec<(String, String)> {
        let found = super::super::odd::list(&self.pool, false).await.unwrap();
        let twice = found.into_iter().filter(|f| f.kind == Kind::SameTwice);
        twice.map(|f| (f.path, f.why)).collect()
    }
}

#[tokio::test]
async fn every_copy_but_one_is_listed_and_an_unchanged_file_is_read_once() {
    let home = Home::new().await;
    home.write("films/Film (2000)/Film (2000).mkv", &video(1));
    home.write("shows/Show/Season 01/Show - S01E01.mkv", &video(2));
    home.write("shows/Show/Season 01/Show - S01E02.mkv", &video(2));
    home.write("shows/Show/Season 01/Show - S01E03.mkv", &video(1));
    home.write("shows/Show/Season 01/Show - S01E04.mkv", &video(3));
    // The same at both ends and in the middle, but not between.
    let mut nearly = video(3);
    nearly[100_000] ^= 1;
    home.write("shows/Show/Season 01/Show - S01E05.mkv", &nearly);
    home.scan().await;

    assert_eq!(home.check().await, Report { read: 6, same: 2 });
    let expected = [
        (
            "Show/Season 01/Show - S01E02.mkv",
            "Show - S01E02.mkv is the same file as Show/Season 01/Show - S01E01.mkv",
        ),
        (
            "Show/Season 01/Show - S01E03.mkv",
            "Show - S01E03.mkv is the same file as Film (2000)/Film (2000).mkv in the films library",
        ),
    ]
    .map(|(path, why)| (path.to_owned(), why.to_owned()));
    assert_eq!(home.listed().await, expected);
    assert_eq!(home.check().await, Report { read: 0, same: 2 });

    // One that's different now, and one that's gone, leave the list.
    home.write(
        "shows/Show/Season 01/Show - S01E02.mkv",
        &video(9)[..399_999],
    );
    std::fs::remove_file(home.dir.path().join("films/Film (2000)/Film (2000).mkv")).unwrap();
    home.scan().await;
    assert_eq!(home.check().await.same, 0);
    assert_eq!(home.listed().await, []);
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM file_hashes")
        .fetch_one(&home.pool)
        .await
        .unwrap();
    assert_eq!(kept, 4, "only of files that still have another's size");
}

#[tokio::test]
async fn a_file_under_two_names_and_small_ones_arent_kept_twice() {
    let home = Home::new().await;
    home.write("films/One (2000)/One (2000).mkv", &video(1));
    let two = home.dir.path().join("films/Two (2001)");
    std::fs::create_dir_all(&two).unwrap();
    std::fs::hard_link(
        home.dir.path().join("films/One (2000)/One (2000).mkv"),
        two.join("Two (2001).mkv"),
    )
    .unwrap();
    home.write("films/Three (2002)/Three (2002).mkv", b"small");
    home.write("films/Four (2003)/Four (2003).mkv", b"small");
    home.scan().await;
    assert_eq!(home.check().await, Report::default());
}

#[tokio::test]
async fn one_dismissed_stays_so_and_one_listed_for_something_else_stays_that() {
    let home = Home::new().await;
    for name in ["One (2000)", "Two (2001)", "Three (2002)"] {
        home.write(&format!("films/{name}/{name}.mkv"), &video(1));
    }
    home.scan().await;
    assert_eq!(home.check().await.same, 2);
    let found = super::super::odd::list(&home.pool, false).await.unwrap();
    super::super::odd::dismiss(&home.pool, &[found[0].id], true)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE library_findings SET kind = 'damaged', other_library_id = NULL,
             other_rel_path = NULL, other_modified_at = NULL WHERE id = ?",
    )
    .bind(found[1].id)
    .execute(&home.pool)
    .await
    .unwrap();
    assert_eq!(home.check().await, Report { read: 0, same: 1 });
    assert_eq!(home.listed().await, [], "dismissed still");
    let left = super::super::odd::list(&home.pool, false).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].kind, Kind::Damaged);
}

#[tokio::test]
async fn picking_every_copy_listed_leaves_the_one_that_isnt() {
    let home = Home::new().await;
    let names = ["One (2000)", "Two (2001)", "Three (2002)"];
    for name in names {
        home.write(&format!("films/{name}/{name}.mkv"), &video(1));
    }
    home.scan().await;
    home.check().await;
    let found = super::super::odd::list(&home.pool, false).await.unwrap();
    let ids: Vec<i64> = found.iter().map(|f| f.id).collect();
    let films = home.dir.path().join("films");
    let there = || {
        names
            .iter()
            .filter(|n| films.join(format!("{n}/{n}.mkv")).exists())
            .count()
    };

    let done = crate::upgrades::trash_found(&home.pool, &ids)
        .await
        .unwrap();
    assert_eq!((done.moved, done.left.len(), there()), (2, 0, 1));
}

#[tokio::test]
async fn a_copy_stays_when_the_other_changed_or_went() {
    let home = Home::new().await;
    for name in ["One (2000)", "Two (2001)"] {
        home.write(&format!("films/{name}/{name}.mkv"), &video(1));
    }
    home.scan().await;
    home.check().await;
    let found = super::super::odd::list(&home.pool, false).await.unwrap();
    let copy = home.dir.path().join("films").join(&found[0].path);
    let films = home.dir.path().join("films");
    let other = ["One (2000)/One (2000).mkv", "Two (2001)/Two (2001).mkv"]
        .map(|rel| films.join(rel))
        .into_iter()
        .find(|path| *path != copy)
        .unwrap();
    let refused = async || {
        let done = crate::upgrades::trash_found(&home.pool, &[found[0].id])
            .await
            .unwrap();
        assert_eq!(done.moved, 0);
        assert!(copy.exists());
        done.left[0].why.clone()
    };
    let why = "the other copy has changed or isn't there any more";
    std::fs::write(&other, b"something else").unwrap();
    assert_eq!(refused().await, why);
    std::fs::remove_file(&other).unwrap();
    assert_eq!(refused().await, why);
}

#[tokio::test]
async fn what_was_noted_before_and_dismissed_is_kept_by_the_upgrade() {
    use sqlx::migrate::Migrator;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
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
            .filter(|m| m.version < 490)
            .cloned()
            .collect(),
        ..Migrator::DEFAULT
    };
    before.run(&pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (4, 'films', 'movies', '/f');
         INSERT INTO library_findings (id, library_id, rel_path, kind, why, size, found_at,
             dismissed_at, modified_at)
         VALUES (7, 4, 'a.exe', 'runs', 'a program', 9, 10, 11, 12),
                (8, 4, 'Gone', 'empty_folder', 'an empty folder', 0, 10, NULL, NULL)",
    )
    .execute(&pool)
    .await
    .unwrap();
    all.run(&pool).await.unwrap();
    type Row = (i64, String, String, i64, i64, Option<i64>, Option<i64>);
    let kept: Vec<Row> = sqlx::query_as(
        "SELECT id, rel_path, kind, size, found_at, dismissed_at, modified_at
         FROM library_findings ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let expected = [
        (7, "a.exe".into(), "runs".into(), 9, 10, Some(11), Some(12)),
        (8, "Gone".into(), "empty_folder".into(), 0, 10, None, None),
    ];
    assert_eq!(kept, expected);
    // One kept twice has to say where the other is.
    let alone = "INSERT INTO library_findings (library_id, rel_path, kind, why, size, found_at)
                 VALUES (4, 'b.mkv', 'same_twice', '', 1, 1)";
    assert!(sqlx::query(alone).execute(&pool).await.is_err());
}

#[tokio::test]
async fn one_file_reached_two_ways_isnt_a_copy_and_is_put_back_if_it_was_taken_for_one() {
    let home = Home::new().await;
    home.write("films/One (2000)/One (2000).mkv", &video(1));
    // As a share mounted twice.
    let (films, shows) = (home.dir.path().join("films"), home.dir.path().join("shows"));
    std::os::unix::fs::symlink(&films, &shows).unwrap();
    home.scan().await;
    assert_eq!(home.check().await, Report::default());

    let file = films.join("One (2000)/One (2000).mkv");
    let modified = file.metadata().unwrap().mtime();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO library_findings (library_id, rel_path, kind, why, size, found_at,
             modified_at, other_library_id, other_rel_path, other_modified_at)
         SELECT f.id, ?1, 'same_twice', '', 400000, 1, ?2, s.id, ?1, ?2
         FROM libraries f, libraries s WHERE f.name = 'films' AND s.name = 'shows'
         RETURNING id",
    )
    .bind("One (2000)/One (2000).mkv")
    .bind(modified)
    .fetch_one(&home.pool)
    .await
    .unwrap();
    let done = crate::upgrades::trash_found(&home.pool, &[id])
        .await
        .unwrap();
    assert_eq!(done.moved, 0);
    assert_eq!(
        done.left[0].why,
        "the other copy is this same file, reached another way"
    );
    assert_eq!(std::fs::read(&file).unwrap(), video(1));
}
