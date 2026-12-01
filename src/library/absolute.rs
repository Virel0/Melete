//! Episodes numbered from the first ("Frieren - 05"): the scanner records the number, and
//! once a show is matched, this works out its season and episode by counting through the
//! episode list of the order the show follows, seasons in order and specials (season 0) left
//! out. A name that gives a season and episode as well ("Show - S06E05 - 120") keeps them under
//! TMDB's own order, and is counted by its number under an episode group, whose seasons aren't
//! the ones the name was written for.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::LazyLock;

use regex::Regex;
use sqlx::SqlitePool;

use super::parse::EpisodeNumber;

/// A number from the first episode after a season and episode ("S06E05 - 120 - Title").
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bS\d{1,4}E\d{1,4}\s*-\s*(\d{2,4})(?:v\d)?\s*(?:-|\[|\(|$)")
        .expect("the pattern is valid")
});

/// A number from the first episode before a season and episode ("Show - 120 (S06E05)").
static BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)-\s*(\d{2,4})(?:v\d)?\s*(?:-\s*|\(|\[)\s*S\d{1,4}E\d{1,4}\b")
        .expect("the pattern is valid")
});

/// The number from the first episode a name gives beside its season and episode, as Sonarr names
/// anime ("Show - S06E05 - 120 - Title"): for one episode only, and only a number that could
/// count to it (no smaller than the episode's own, not a resolution or a year).
pub(super) fn beside(stem: &str, named: &EpisodeNumber) -> Option<i64> {
    if named.episode_end.is_some() {
        return None;
    }
    let caps = AFTER.captures(stem).or_else(|| BEFORE.captures(stem))?;
    let number: i64 = caps[1].parse().ok()?;
    let resolution_like =
        matches!(number, 480 | 576 | 720 | 1080 | 2160) || (1900..=2099).contains(&number);
    (number >= named.episode.max(1) && !resolution_like).then_some(number)
}

/// The season and episode a file's name gives, if any.
pub(crate) fn named(rel_path: &str) -> Option<EpisodeNumber> {
    super::scan::episode_of(super::scan::stem(rel_path)).0
}

/// Season, episode, last episode, and whether they were worked out from the absolute number.
pub(crate) type Placed = (i64, i64, Option<i64>, bool);

/// Where a file numbered from the first episode (`absolute`) goes in the order a show follows:
/// `list`, its episodes in order, specials left out; `group`, whether it's an episode group.
/// The season and episode its name gives too (`named`) stand under TMDB's own order, and for
/// specials, and when its number has no place in the list. None: nowhere.
pub(crate) fn place(
    named: Option<&EpisodeNumber>,
    absolute: i64,
    group: bool,
    list: &[(i64, i64)],
) -> Option<Placed> {
    let by_name = named.map(|n| (n.season, n.episode, n.episode_end, false));
    if named.is_some_and(|n| !group || n.season == 0) {
        return by_name;
    }
    usize::try_from(absolute - 1)
        .ok()
        .and_then(|i| list.get(i))
        .map(|&(season, episode)| (season, episode, None, true))
        .or(by_name)
}

/// Gives season and episode numbers to files that have an absolute one, for matched shows. A
/// number past the end of the list is left alone. Returns how many files it numbered (or
/// renumbered, when the list or the order changed).
pub async fn number(pool: &SqlitePool) -> anyhow::Result<usize> {
    let mut tx = crate::db::write(pool).await?;
    let numbered = number_in(&mut tx).await?;
    tx.commit().await?;
    Ok(numbered)
}

/// [`number`], in a transaction already open: a switch of order's, so files are counted through
/// the new order with it. A file numbered before whose number has no place in the list now loses
/// its season and episode, which would be another episode's.
pub(crate) async fn number_in(conn: &mut sqlx::SqliteConnection) -> anyhow::Result<usize> {
    #[derive(sqlx::FromRow)]
    struct File {
        id: i64,
        show: i64,
        rel_path: String,
        absolute: i64,
        group: bool,
        season: Option<i64>,
        episode: Option<i64>,
        episode_end: Option<i64>,
        mapped: bool,
    }
    let files: Vec<File> = sqlx::query_as(
        "SELECT f.id, s.match_tmdb_id AS show, f.rel_path, f.absolute_episode AS absolute,
             EXISTS (SELECT 1 FROM series_orders o WHERE o.series_tmdb_id = s.match_tmdb_id
                     AND o.group_id IS NOT NULL) AS \"group\",
             f.season, f.episode, f.episode_end, f.mapped = 1 AS mapped
         FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE f.absolute_episode IS NOT NULL
           AND f.missing_since IS NULL AND s.match_tmdb_id IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut lists: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    let mut numbered = 0;
    for file in files {
        let list = match lists.entry(file.show) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(
                sqlx::query_as(
                    "SELECT season, episode FROM episodes_in_order
                     WHERE series_tmdb_id = ? AND season > 0 ORDER BY season, episode",
                )
                .bind(file.show)
                .fetch_all(&mut *conn)
                .await?,
            ),
        };
        let placed = place(
            named(&file.rel_path).as_ref(),
            file.absolute,
            file.group,
            list,
        );
        let now = file
            .season
            .zip(file.episode)
            .map(|(s, e)| (s, e, file.episode_end, file.mapped));
        if placed == now {
            continue;
        }
        let (season, episode, episode_end, mapped) = placed
            .map_or((None, None, None, false), |p| {
                (Some(p.0), Some(p.1), p.2, p.3)
            });
        sqlx::query(
            "UPDATE media_files SET season = ?, episode = ?, episode_end = ?, mapped = ?
             WHERE id = ?",
        )
        .bind(season)
        .bind(episode)
        .bind(episode_end)
        .bind(mapped)
        .bind(file.id)
        .execute(&mut *conn)
        .await?;
        numbered += 1;
    }
    Ok(numbered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, LibraryKind, scan};

    #[test]
    fn a_number_from_the_first_is_read_beside_a_season_and_episode() {
        let read = |stem: &str| {
            let (named, absolute) = super::super::scan::episode_of(stem);
            (named.map(|n| (n.season, n.episode)), absolute)
        };
        for (stem, episode, absolute) in [
            ("Show - S06E05 - 120 - Title", 5, Some(120)),
            ("Show - S06E05 - 120 [1080p]", 5, Some(120)),
            ("Show - S06E05 - 120v2", 5, Some(120)),
            ("Show - 120 (S06E05)", 5, Some(120)),
            ("Show - S06E05", 5, None),
            // An episode title, a resolution, or a number too small to count to it.
            ("Show - S06E05 - 24 Hours", 5, None),
            ("Show - S06E05 - 1080p", 5, None),
            ("Show - S06E05 - 1080 - Title", 5, None),
            ("Show - S06E25 - 12 - Title", 25, None),
        ] {
            assert_eq!(read(stem), (Some((6, episode)), absolute), "{stem}");
        }
        // Several episodes: one number can't say which.
        assert_eq!(read("Show - S06E05-E06 - 120 - Title").1, None);
        assert_eq!(read("Frieren - 05"), (None, Some(5)));
    }

    #[tokio::test]
    async fn numbers_anime_through_tmdbs_episode_list_and_keeps_it_across_scans() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "Frieren/[Group] Frieren - 05 [1080p].mkv",
            "Frieren/[Group] Frieren - 30 [1080p].mkv",
            "Frieren/[Group] Frieren - 99 [1080p].mkv",
            "Frieren/Frieren - S01E01.mkv",
            "Spy x Family/[SubsPlease] Spy x Family Season 2 - 05 (1080p).mkv",
        ] {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let pool = crate::db::open_in_memory().await;
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'anime', 'shows', ?)")
            .bind(dir.path().to_string_lossy().into_owned())
            .execute(&pool)
            .await
            .unwrap();
        let library = Library {
            id: 1,
            name: "anime".into(),
            kind: LibraryKind::Shows,
            path: dir.path().to_path_buf(),
        };
        scan(&pool, &library).await.unwrap();
        // TMDB: season 1 has 28 episodes, season 2 has 10, plus a special.
        sqlx::query("INSERT INTO tmdb_series (tmdb_id, name, genres, fetched_at) VALUES (209867, 'Frieren', '[]', 0)")
            .execute(&pool)
            .await
            .unwrap();
        for (season, count) in [(0, 1), (1, 28), (2, 10)] {
            for episode in 1..=count {
                sqlx::query("INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id) VALUES (209867, ?, ?, ?)")
                    .bind(season)
                    .bind(episode)
                    .bind(season * 1000 + episode)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
        }
        let numbers = || async {
            let rows: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT rel_path, season, episode FROM media_files ORDER BY rel_path",
            )
            .fetch_all(&pool)
            .await
            .unwrap();
            rows
        };
        // Not matched yet: nothing to count through.
        assert_eq!(number(&pool).await.unwrap(), 0);
        sqlx::query("UPDATE series SET match_tmdb_id = 209867 WHERE parsed_title = 'Frieren'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(number(&pool).await.unwrap(), 2);
        let expected = vec![
            ("Frieren/Frieren - S01E01.mkv".to_owned(), Some(1), Some(1)),
            (
                "Frieren/[Group] Frieren - 05 [1080p].mkv".to_owned(),
                Some(1),
                Some(5),
            ),
            // Past season 1's 28, specials skipped: season 2, episode 2.
            (
                "Frieren/[Group] Frieren - 30 [1080p].mkv".to_owned(),
                Some(2),
                Some(2),
            ),
            // Past the end of TMDB's list: left alone.
            (
                "Frieren/[Group] Frieren - 99 [1080p].mkv".to_owned(),
                None,
                None,
            ),
            // An anime season in the name is read at scan time.
            (
                "Spy x Family/[SubsPlease] Spy x Family Season 2 - 05 (1080p).mkv".to_owned(),
                Some(2),
                Some(5),
            ),
        ];
        assert_eq!(numbers().await, expected);
        // A rescan keeps what was worked out, and there's nothing new to number.
        scan(&pool, &library).await.unwrap();
        assert_eq!(numbers().await, expected);
        assert_eq!(number(&pool).await.unwrap(), 0);
    }
}
