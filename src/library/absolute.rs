//! Episodes numbered from the first ("Frieren - 05"): the scanner records the number, and
//! once a show is matched, this works out its season and episode by counting through the
//! episode list of the order the show follows, seasons in order and specials (season 0) left
//! out. A name that gives a season and episode as well ("Show - S06E05 - 120") keeps them under
//! TMDB's own order while they're one of its episodes, and is counted by its number under an
//! episode group, whose seasons aren't the ones the name was written for. A name whose season and
//! episode are no episode of the order, with an episode number past that season's end
//! ("Show - S21E481": seasons split another way, episodes numbered from the first), is counted
//! by its episode number.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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

/// The season and episode a file's name gives, and the number from the first episode it gives.
pub(crate) fn named(rel_path: &str) -> (Option<EpisodeNumber>, Option<i64>) {
    super::scan::episode_of(super::scan::stem(rel_path))
}

/// Season, episode, last episode, and whether they were worked out from the absolute number.
pub(crate) type Placed = (i64, i64, Option<i64>, bool);

/// The seasons a show's names (season, first and last episode) number from the first episode
/// rather than within the season: each of their episodes comes after every earlier season's
/// ("S02E33" after "S01E32"). The first season is never one.
pub(crate) fn continuing(names: impl IntoIterator<Item = (i64, i64, i64)>) -> BTreeSet<i64> {
    let mut spans: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for (season, first, last) in names.into_iter().filter(|n| n.0 > 0) {
        let span = spans.entry(season).or_insert((first, last));
        *span = (span.0.min(first), span.1.max(last));
    }
    let mut seasons = BTreeSet::new();
    let mut before: Option<i64> = None;
    for (season, (first, last)) in spans {
        if before.is_some_and(|b| first > b) {
            seasons.insert(season);
        }
        before = Some(before.map_or(last, |b| b.max(last)));
    }
    seasons
}

/// The number from the first episode a name's season and episode stand for in the order (`list`,
/// its episodes in order, specials left out) when they're none of its episodes: a single
/// episode, in a season the show's names number from the first ([`continuing`]), whose number
/// is past its season's last in the order and within the order's count ("S21E481").
fn counted_from_first(named: &EpisodeNumber, list: &[(i64, i64)]) -> Option<i64> {
    if named.season <= 0 || named.episode_end.is_some() {
        return None;
    }
    if list.contains(&(named.season, named.episode)) {
        return None;
    }
    let in_season = list.iter().filter(|(s, _)| *s == named.season).count();
    let episode = usize::try_from(named.episode).ok()?;
    (episode > in_season && episode <= list.len()).then_some(named.episode)
}

/// Where a file goes in the order a show follows (`list`, its episodes in order, specials left
/// out; `group`, whether it's an episode group), from the season and episode its name gives
/// (`named`, in a season the show's names number from the first when `continues`) and the
/// number from the first episode it gives (`given`): the place, and the number from the first
/// it goes by. The name's season and episode stand for specials, under TMDB's own order while
/// they're one of its episodes, and when there's no number or it has no place in the list.
/// None: nowhere.
pub(crate) fn place(
    named: Option<&EpisodeNumber>,
    given: Option<i64>,
    (group, continues): (bool, bool),
    list: &[(i64, i64)],
) -> (Option<Placed>, Option<i64>) {
    let absolute = given.or_else(|| {
        named
            .filter(|_| continues)
            .and_then(|n| counted_from_first(n, list))
    });
    let by_name = named.map(|n| (n.season, n.episode, n.episode_end, false));
    let name_stands =
        named.is_some_and(|n| n.season == 0 || (!group && list.contains(&(n.season, n.episode))));
    if name_stands {
        return (by_name, absolute);
    }
    let counted = absolute
        .and_then(|a| usize::try_from(a - 1).ok())
        .and_then(|i| list.get(i))
        .map(|&(season, episode)| (season, episode, None, true));
    (counted.or(by_name), absolute)
}

/// Gives season and episode numbers to files numbered from the first episode, for matched shows,
/// and to files whose season and episode are none of the order's ([`place`]). A number past the
/// end of the list is left alone. Returns how many files it numbered (or renumbered, when the
/// list or the order changed).
pub async fn number(pool: &SqlitePool) -> anyhow::Result<usize> {
    let mut tx = crate::db::write(pool).await?;
    let numbered = number_in(&mut tx).await?;
    tx.commit().await?;
    Ok(numbered)
}

/// The seasons a show's names number from the first ([`continuing`]): those of its files named by
/// season and episode alone, as the scan read them, and the names of `more`.
async fn continuing_in<'a>(
    conn: &mut sqlx::SqliteConnection,
    show: i64,
    more: impl Iterator<Item = &'a Option<EpisodeNumber>>,
) -> sqlx::Result<BTreeSet<i64>> {
    let mut names: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT f.season, f.episode, coalesce(f.episode_end, f.episode)
         FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE s.match_tmdb_id = ? AND f.missing_since IS NULL AND f.season > 0
           AND f.mapped = 0 AND f.absolute_episode IS NULL",
    )
    .bind(show)
    .fetch_all(conn)
    .await?;
    names.extend(
        more.flatten()
            .map(|n| (n.season, n.episode, n.episode_end.unwrap_or(n.episode))),
    );
    Ok(continuing(names))
}

/// Each show's episodes in the order it follows, specials left out.
async fn lists_of(
    conn: &mut sqlx::SqliteConnection,
    shows: impl Iterator<Item = i64>,
) -> sqlx::Result<HashMap<i64, Vec<(i64, i64)>>> {
    let mut lists = HashMap::new();
    for show in shows {
        if let Entry::Vacant(new) = lists.entry(show) {
            new.insert(
                sqlx::query_as(
                    "SELECT season, episode FROM episodes_in_order
                     WHERE series_tmdb_id = ? AND season > 0 ORDER BY season, episode",
                )
                .bind(show)
                .fetch_all(&mut *conn)
                .await?,
            );
        }
    }
    Ok(lists)
}

/// A file [`number_in`] may number.
#[derive(sqlx::FromRow)]
struct File {
    id: i64,
    show: i64,
    rel_path: String,
    absolute: Option<i64>,
    group: bool,
    season: Option<i64>,
    episode: Option<i64>,
    episode_end: Option<i64>,
    mapped: bool,
    /// Numbered from the first episode, recognised, or named as no episode of the order: always
    /// numbered; any other file only when its name gives a title.
    candidate: bool,
}

/// What a file's row says of its episode: season, episode, last episode, whether they were
/// worked out rather than read from its name, and its number from the first episode.
type Numbers = (Option<i64>, Option<i64>, Option<i64>, bool, Option<i64>);

impl File {
    fn numbers(&self) -> Numbers {
        (
            self.season,
            self.episode,
            self.episode_end,
            self.mapped,
            self.absolute,
        )
    }
}

/// [`number`], in a transaction already open: a switch of order's, so files are counted through
/// the new order with it. A file numbered before whose number has no place in the list now loses
/// its season and episode, which would be another episode's (or gets its name's back). A file
/// whose name is no episode of the order is recognised when it can be
/// ([`super::recognise`]), and counted as the episode it is. A file whose name gives the title of
/// another episode than its numbers make it is counted as that one, or as none of the order's
/// when the order leaves that one out, never as the episode its numbers say.
pub(crate) async fn number_in(conn: &mut sqlx::SqliteConnection) -> anyhow::Result<usize> {
    let mut files: Vec<File> = sqlx::query_as(
        "SELECT f.id, s.match_tmdb_id AS show, f.rel_path, f.absolute_episode AS absolute,
             EXISTS (SELECT 1 FROM series_orders o WHERE o.series_tmdb_id = s.match_tmdb_id
                     AND o.group_id IS NOT NULL) AS \"group\",
             f.season, f.episode, f.episode_end, f.mapped = 1 AS mapped,
             (f.absolute_episode IS NOT NULL OR f.mapped = 1
              OR (f.season > 0
                  AND NOT EXISTS (SELECT 1 FROM episodes_in_order e
                                  WHERE e.series_tmdb_id = s.match_tmdb_id
                                    AND e.season = f.season AND e.episode = f.episode)))
                 AS candidate
         FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE f.missing_since IS NULL AND s.match_tmdb_id IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    files.retain(|f| f.candidate || super::recognise::gives_title(super::scan::stem(&f.rel_path)));
    let parsed: Vec<_> = files.iter().map(|f| named(&f.rel_path)).collect();
    let mut continuing: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    for show in files.iter().map(|f| f.show) {
        if let Entry::Vacant(new) = continuing.entry(show) {
            let names = files.iter().zip(&parsed).filter(|(f, _)| f.show == show);
            new.insert(continuing_in(&mut *conn, show, names.map(|(_, p)| &p.0)).await?);
        }
    }
    let lists = lists_of(&mut *conn, files.iter().map(|f| f.show)).await?;
    // Placed as their names and numbers say; then those whose names are no episode of the order
    // (strays), each show's together, as recognised.
    let mut placements = Vec::with_capacity(files.len());
    let mut strays: HashMap<i64, Vec<(i64, i64, i64)>> = HashMap::new();
    for (file, (named, given)) in files.iter().zip(&parsed) {
        let list = &lists[&file.show];
        let continues = named
            .as_ref()
            .is_some_and(|n| continuing[&file.show].contains(&n.season));
        let (placed, absolute) = place(named.as_ref(), *given, (file.group, continues), list);
        // Numbered from the first episode, it's left to that number.
        let stray =
            placed.filter(|p| absolute.is_none() && !p.3 && p.0 > 0 && !list.contains(&(p.0, p.1)));
        if let Some((season, first, last, _)) = stray {
            let last = last.unwrap_or(first).min(first + 99);
            strays
                .entry(file.show)
                .or_default()
                .push((season, first, last));
        }
        placements.push((placed, absolute, stray.is_some()));
    }
    let mut known: HashMap<i64, super::recognise::Known> = HashMap::new();
    let mut numbered = super::recognise::forget_unmatched(&mut *conn).await?;
    for ((file, (named, _)), (placed, absolute, stray)) in
        files.into_iter().zip(parsed).zip(placements)
    {
        let numbers = match &named {
            Some(named) => {
                let known = match known.entry(file.show) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(new) => {
                        let strays = strays.get(&file.show).map_or(&[][..], Vec::as_slice);
                        new.insert(super::recognise::known(&mut *conn, file.show, strays).await?)
                    }
                };
                recognised(known, &file.rel_path, named, (placed, absolute, stray))
            }
            None => numbers_of(placed, absolute),
        };
        if numbers == file.numbers() {
            continue;
        }
        let (season, episode, episode_end, mapped, absolute) = numbers;
        sqlx::query(
            "UPDATE media_files SET season = ?, episode = ?, episode_end = ?, mapped = ?,
                 absolute_episode = ?
             WHERE id = ?",
        )
        .bind(season)
        .bind(episode)
        .bind(episode_end)
        .bind(mapped)
        .bind(absolute)
        .bind(file.id)
        .execute(&mut *conn)
        .await?;
        let was = file.numbers();
        if (numbers.0, numbers.1, numbers.2, numbers.3) != (was.0, was.1, was.2, was.3) {
            numbered += 1;
        }
    }
    Ok(numbered)
}

/// A file's [`Numbers`] from where it's placed and its number from the first episode.
fn numbers_of(placed: Option<Placed>, absolute: Option<i64>) -> Numbers {
    let (season, episode, end, mapped) = placed.map_or((None, None, None, false), |p| {
        (Some(p.0), Some(p.1), p.2, p.3)
    });
    (season, episode, end, mapped, absolute)
}

/// Where a file whose name (`rel_path`) gives `named` goes, placed as its name and numbers say
/// (`placed`, its number from the first episode `absolute`, and whether it's a stray): a stray as
/// recognised ([`super::recognise::recognise`]); then any file where its title says, when that's
/// another episode ([`super::recognise::by_its_title`]), or in none of the order's when the order
/// leaves that one out, kept as worked out so that a scan doesn't give it its name's numbers back.
fn recognised(
    known: &super::recognise::Known,
    rel_path: &str,
    named: &EpisodeNumber,
    (placed, absolute, stray): (Option<Placed>, Option<i64>, bool),
) -> Numbers {
    let stem = super::scan::stem(rel_path);
    let placed = if stray {
        super::recognise::recognise(known, stem, named).or(placed)
    } else {
        placed
    };
    match super::recognise::by_its_title(known, stem, named) {
        Some(Some((season, episode))) if placed.is_none_or(|p| (p.0, p.1) != (season, episode)) => {
            numbers_of(Some((season, episode, None, true)), absolute)
        }
        Some(None) => (None, None, None, true, absolute),
        _ => numbers_of(placed, absolute),
    }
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
        // Underscores for spaces, and an episode numbered from the first.
        assert_eq!(
            read("Long_Shōw_-_S21E481_-_Long_Shōw"),
            (Some((21, 481)), None)
        );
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
