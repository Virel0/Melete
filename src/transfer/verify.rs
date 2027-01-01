//! Checking a copied movie or episode is the title it's for before it's put in place: how long
//! its video runs, against TMDB's runtime. A release can carry the right name
//! and hold another film; one that runs far longer or shorter than the title is held back.
//!
//! The tolerances are wide enough for real releases: a cut a few minutes off (credits, PAL
//! speed-up at 4%) and a longer one (an extended or director's cut) pass, a different film
//! rarely does. Music isn't checked.

use std::collections::HashMap;

#[cfg(all(feature = "pieria", target_os = "linux"))]
pub(super) mod audio;
mod inspection;
mod named;

use super::*;
use crate::release::{self, Episodes};
use named::{another_episode, episodes_of};

/// How long a download's videos should run, from TMDB's runtimes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expected {
    /// A movie: its runtime in seconds, and whether the release names a longer cut.
    Movie { seconds: f64, longer_cut: bool },
    /// Episodes of one season: each one's runtime in seconds that TMDB has, and the episodes the
    /// release name holds, for a file whose own name says none.
    Episodes {
        season: i64,
        runtimes: HashMap<i64, f64>,
        release: Episodes,
        /// For each file named with numbers from the first episode, the episodes of the season
        /// they are in the order the series follows; None when they aren't any of its episodes.
        numbered: HashMap<String, Option<Vec<i64>>>,
    },
}

/// What a check needs: the runtimes to expect, and ffprobe to read the files' (None when it
/// isn't known, which holds a checked download back).
pub(crate) struct Check {
    /// The runtimes to expect; None when TMDB has none (nothing to compare).
    pub(crate) expected: Option<Expected>,
    /// The language the profile needs audio or subtitles in (`needs`); None for none.
    pub(crate) needs: Option<crate::languages::Language>,
    pub(crate) ffprobe: Option<PathBuf>,
    /// How long the longest video ran when it was checked, for an admin's later override.
    pub(crate) measured: std::sync::Mutex<Option<f64>>,
}

/// Edition words that mean a cut longer than the one TMDB times.
static LONGER_CUT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)\b(extended|director'?s[ ._-]?cut|uncut|unrated|ultimate|redux|final[ ._-]?cut|special[ ._-]?edition|unabridged)\b",
    )
    .expect("a valid pattern")
});

/// The runtimes a movie or episode download is checked against; None when TMDB has none for it
/// (nothing to compare, so it's placed as before) or it's music.
pub(crate) async fn expected(pool: &SqlitePool, row: &Row) -> anyhow::Result<Option<Expected>> {
    // An admin said the runtime is right after all: the last held-back film's, or no check.
    if let Some(title) = row.target().map(crate::runtime_checks::title_of)
        && let Some(instead) = crate::runtime_checks::override_for(pool, title).await?
    {
        return Ok(match (instead, row.wanted_movie_id) {
            (Some(seconds), Some(_)) => Some(Expected::Movie {
                seconds,
                longer_cut: LONGER_CUT.is_match(&row.title),
            }),
            _ => None,
        });
    }
    if let Some(movie) = row.wanted_movie_id {
        let minutes: Option<i64> = sqlx::query_scalar(
            "SELECT t.runtime_minutes FROM wanted_movies w JOIN tmdb_movies t ON t.tmdb_id = w.tmdb_id
             WHERE w.id = ?",
        )
        .bind(movie)
        .fetch_optional(pool)
        .await?
        .flatten();
        return Ok(minutes.filter(|m| *m > 0).map(|m| Expected::Movie {
            seconds: m as f64 * 60.0,
            longer_cut: LONGER_CUT.is_match(&row.title),
        }));
    }
    let (Some(series), Some(season)) = (row.wanted_series_id, row.season) else {
        return Ok(None);
    };
    let runtimes: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT e.episode, e.runtime_minutes FROM wanted_series w
         JOIN episodes_in_order e ON e.series_tmdb_id = w.tmdb_id
         WHERE w.id = ? AND e.season = ? AND e.runtime_minutes > 0",
    )
    .bind(series)
    .bind(season)
    .fetch_all(pool)
    .await?;
    if runtimes.is_empty() {
        return Ok(None);
    }
    let (release, numbered) = numbered_in_order(pool, row, season).await?;
    Ok(Some(Expected::Episodes {
        season,
        runtimes: runtimes
            .into_iter()
            .map(|(e, m)| (e, m as f64 * 60.0))
            .collect(),
        release,
        numbered,
    }))
}

/// The release's episodes, and each of its files named with numbers from the first episode, as
/// the order the series follows makes them in `season`, as grabbing placed them: by the file's
/// own number, never a guess.
async fn numbered_in_order(
    pool: &SqlitePool,
    row: &Row,
    season: i64,
) -> anyhow::Result<(Episodes, HashMap<String, Option<Vec<i64>>>)> {
    let release = release::parse(&row.title).episodes;
    let wanted = match row.target() {
        Some(target @ Target::Series { .. }) => crate::search::load_wanted(pool, target).await?,
        _ => None,
    };
    let Some(wanted) = wanted else {
        return Ok((release, HashMap::new()));
    };
    let in_season = |mapped: Result<Episodes, String>| match mapped {
        Ok(Episodes::Standard {
            season: s,
            episodes,
        }) if s == season => Some(episodes),
        _ => None,
    };
    let release = match crate::search::numbered_in_order(pool, &wanted, &release).await? {
        Ok(mapped) => mapped,
        Err(_) => release,
    };
    let files: Vec<TorrentFile> = match row.files.as_deref() {
        Some(files) => serde_json::from_str(files)?,
        None => Vec::new(),
    };
    let mut numbered = HashMap::new();
    for file in files {
        let name = file.path.rsplit('/').next().unwrap_or_default().to_owned();
        let named = release::parse(&name).episodes;
        if matches!(named, Episodes::Absolute(_)) {
            let mapped = crate::search::numbered_in_order(pool, &wanted, &named).await?;
            numbered.insert(name, in_season(mapped));
        }
    }
    Ok((release, numbered))
}

/// Whether a movie file of `file` seconds can be the film TMDB times at `film`: down to 10% or
/// 10 minutes shorter (whichever is more), and up to 20% or 20 minutes longer, or 60% or 30
/// minutes for a release that names a longer cut.
pub(crate) fn movie_fits(file: f64, film: f64, longer_cut: bool) -> bool {
    let shorter = (film * 0.10).max(600.0);
    let longer = if longer_cut {
        (film * 0.60).max(1800.0)
    } else {
        (film * 0.20).max(1200.0)
    };
    file >= film - shorter && file <= film + longer
}

/// Whether an episode file of `file` seconds can be episodes TMDB times at `episodes` in all:
/// within a third or 8 minutes either way (TMDB's episode runtimes are rounder than a film's).
pub(crate) fn episode_fits(file: f64, episodes: f64) -> bool {
    (file - episodes).abs() <= (episodes / 3.0).max(480.0)
}

/// "2 h 50 m", "42 m", or "12 s" for under a minute.
pub(crate) fn running_time(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as i64;
    let (hours, minutes) = (seconds / 3600, seconds % 3600 / 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, m) => format!("{m} m"),
        (h, m) => format!("{h} h {m} m"),
    }
}

/// A video's destination name and current path, staged or already placed.
pub(crate) struct Video<'a> {
    pub(crate) name: &'a str,
    pub(crate) path: &'a Path,
}

/// Checks the download's videos run as long as the title: Ok when they do, with the few of a
/// pack's set aside that don't (their names, and why); a stop that holds it back as not the
/// title when they don't or a running time can't be read, and a retry when ffprobe can't run or
/// the file can't be opened (which says nothing about the file).
pub(crate) async fn check(
    check: &Check,
    videos: &[Video<'_>],
    beside: &[&str],
) -> Result<Vec<(String, String)>, Stop> {
    let Some(ffprobe) = check.ffprobe.as_deref() else {
        return Err(Stop::Retry(
            "ffprobe isn't available to check how long it runs".into(),
        ));
    };
    let mut durations = Vec::with_capacity(videos.len());
    for video in videos {
        let seconds = match inspection::inspect(ffprobe, check, video, videos.len()).await {
            Ok(info) => {
                if let Some(needed) = &check.needs
                    && let Some(why) = super::needs::lacking(video.name, &info, beside, needed)
                {
                    return Err(Stop::Unsuitable(why));
                }
                if info.video.is_empty() {
                    return Err(Stop::NotTheTitle(format!(
                        "{} has no picture, so it isn't a video",
                        video.name
                    )));
                }
                info.duration_seconds.filter(|s| *s > 0.0)
            }
            Err(crate::probe::ProbeError::Failed(why)) => {
                return Err(unreadable(video.name, &why));
            }
            Err(other) => {
                return Err(Stop::Retry(format!(
                    "checking how long {} runs: {other}",
                    video.name
                )));
            }
        };
        let Some(seconds) = seconds else {
            return Err(unreadable(video.name, "ffprobe found no running time"));
        };
        durations.push((video.name, seconds));
    }
    fits(check, &durations)
}

/// Compares how long each video runs with the title, as [`check`] does once it has read them.
pub(super) fn fits(
    check: &Check,
    durations: &[(&str, f64)],
) -> Result<Vec<(String, String)>, Stop> {
    if let Ok(mut measured) = check.measured.lock() {
        *measured = durations.iter().map(|d| d.1).reduce(f64::max);
    }
    let Some(expected) = &check.expected else {
        return Ok(Vec::new());
    };
    match expected {
        Expected::Movie {
            seconds: film,
            longer_cut,
        } => movie_matches(durations, *film, *longer_cut).map(|()| Vec::new()),
        Expected::Episodes {
            season,
            runtimes,
            release,
            numbered,
        } => {
            // A few odd videos in a pack (one mislabelled or cut wrong) are set aside and the
            // rest placed. More than a quarter of them, or the only one, and it may be another
            // title: nothing is.
            let only = durations.len() == 1;
            let odd: Vec<(&str, String)> = durations
                .iter()
                .filter_map(|&(name, seconds)| {
                    match episode_matches(name, seconds, only, *season, runtimes, release, numbered)
                    {
                        Err(Stop::NotTheTitle(why)) => Some((name, why)),
                        _ => None,
                    }
                })
                .collect();
            let aside = if odd.len() * 4 <= durations.len() {
                odd
            } else {
                Vec::new()
            };
            let kept: Vec<(&str, f64)> = durations
                .iter()
                .filter(|(name, _)| !aside.iter().any(|(odd, _)| odd == name))
                .copied()
                .collect();
            episodes_match(&kept, *season, runtimes, release, numbered)?;
            Ok(aside
                .into_iter()
                .map(|(name, why)| (name.to_owned(), why))
                .collect())
        }
    }
}

fn unreadable(name: &str, why: &str) -> Stop {
    let why: String = why
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    Stop::NotTheTitle(format!("couldn't read how long {name} runs ({why})"))
}

/// A movie matches when its longest video does on its own: extras may sit beside the film, but
/// videos never add up to it (a film in parts is held back).
fn movie_matches(durations: &[(&str, f64)], film: f64, longer_cut: bool) -> Result<(), Stop> {
    let Some(&(name, longest)) = durations.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
        return Ok(());
    };
    if movie_fits(longest, film, longer_cut) {
        return Ok(());
    }
    Err(Stop::NotTheTitle(format!(
        "{name} runs {}; the film runs {}",
        running_time(longest),
        running_time(film)
    )))
}

/// Each video whose episodes are known, by its own name or else the release's when it's the
/// only video, must run as long as they do together; one whose runtimes TMDB lacks isn't judged.
/// Among several videos, one whose name says no episode of the season is held back: it can't be
/// told apart from another film.
fn episodes_match(
    durations: &[(&str, f64)],
    season: i64,
    runtimes: &HashMap<i64, f64>,
    release: &Episodes,
    numbered: &HashMap<String, Option<Vec<i64>>>,
) -> Result<(), Stop> {
    let only = durations.len() == 1;
    for &(name, seconds) in durations {
        episode_matches(name, seconds, only, season, runtimes, release, numbered)?;
    }
    Ok(())
}

/// True for a known match, false when the video's runtime cannot be judged.
fn episode_matches(
    name: &str,
    seconds: f64,
    only: bool,
    season: i64,
    runtimes: &HashMap<i64, f64>,
    release: &Episodes,
    numbered: &HashMap<String, Option<Vec<i64>>>,
) -> Result<bool, Stop> {
    let mut parsed = release::parse(name).episodes;
    // Numbered from the first episode: checked as the episode it is, or held back when
    // that can't be told.
    if let Episodes::Absolute(_) = parsed {
        let Some(Some(episodes)) = numbered.get(name) else {
            return Err(Stop::NotTheTitle(format!(
                "{name} is numbered from the first episode, and which episode of season \
                 {season} that is can't be told, so it can't be checked"
            )));
        };
        parsed = Episodes::Standard {
            season,
            episodes: episodes.clone(),
        };
    }
    // Alone, and named as another episode than the release: which of the two it is can't be told.
    if only && let Some(why) = another_episode(name, &parsed, release) {
        return Err(Stop::NotTheTitle(why));
    }
    let Some(episodes) = episodes_of(&parsed, release, season, only) else {
        if only {
            return Ok(false);
        }
        return Err(Stop::NotTheTitle(format!(
            "{name}'s name doesn't say which episode of season {season} it is, so it can't be checked"
        )));
    };
    let Some(expected) = episodes
        .iter()
        .map(|e| runtimes.get(e).copied())
        .sum::<Option<f64>>()
    else {
        return Ok(false);
    };
    if episode_fits(seconds, expected) {
        return Ok(true);
    }
    let which = match episodes {
        [one] => format!("episode {one} runs"),
        [first, .., last] => format!("episodes {first} to {last} run"),
        [] => return Ok(false),
    };
    Err(Stop::NotTheTitle(format!(
        "{name} runs {}; {which} {}",
        running_time(seconds),
        running_time(expected)
    )))
}

/// Checks the copied videos run as long as the title, answering the few of a pack's set aside.
/// When one doesn't and an earlier try already put some of the download's files in the library
/// (or that one), it's held for an admin, naming them: nothing more is placed, and what's there
/// stays until someone looks.
pub(super) async fn check_staged(
    check: &Check,
    staged: &[Staged],
) -> Result<Vec<(String, String)>, Stop> {
    let videos: Vec<Video> = staged
        .iter()
        .filter(|s| has_extension(&s.name, VIDEO) && !s.extra)
        .map(|s| Video {
            name: &s.name,
            path: s.partial.as_deref().unwrap_or(&s.target),
        })
        .collect();
    let placed: Vec<String> = staged
        .iter()
        .filter(|s| s.partial.is_none())
        .map(|s| s.target.display().to_string())
        .collect();
    let beside: Vec<&str> = staged
        .iter()
        .filter(|s| has_extension(&s.name, SUBTITLES))
        .map(|s| s.name.as_str())
        .collect();
    let held = |why: String| {
        Stop::Held(format!(
            "{why}; an earlier try already put {} in the library, so it's held for an admin to check {}",
            placed.join(", "),
            if placed.len() == 1 { "it" } else { "them" }
        ))
    };
    match self::check(check, &videos, &beside).await {
        Err(Stop::NotTheTitle(why) | Stop::Unsuitable(why)) if !placed.is_empty() => Err(held(why)),
        Ok(aside) => {
            let in_place = |name: &String| {
                staged
                    .iter()
                    .any(|s| &s.name == name && s.partial.is_none())
            };
            match aside.iter().find(|(name, _)| in_place(name)) {
                Some((_, why)) => Err(held(why.clone())),
                None => Ok(aside),
            }
        }
        checked => checked,
    }
}

/// `staged` without the videos the check set aside, nor the other files named after them (their
/// subtitles), whose part files are deleted.
pub(super) async fn set_aside(
    pool: &SqlitePool,
    id: i64,
    staged: Vec<Staged>,
    aside: &[(String, String)],
) -> Vec<Staged> {
    if aside.is_empty() {
        return staged;
    }
    let theirs = |s: &Staged| {
        aside.iter().any(|(video, _)| {
            let stem = video
                .rsplit_once('.')
                .map_or(video.as_str(), |(stem, _)| stem);
            // Not another video: "Show - 01.5.mkv" isn't "Show - 01.mkv"'s.
            s.name == *video
                || (!has_extension(&s.name, VIDEO)
                    && s.name
                        .strip_prefix(stem)
                        .is_some_and(|r| r.starts_with('.')))
        })
    };
    let (out, kept): (Vec<Staged>, Vec<Staged>) = staged
        .into_iter()
        .partition(|s| s.partial.is_some() && theirs(s));
    super::contents::drop_staged(pool, id, &out).await;
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: f64 = 60.0;

    #[test]
    fn real_cuts_fit_and_other_films_dont() {
        // PAL speed-up (4% shorter), a cut without long credits, a slightly longer cut.
        assert!(movie_fits(163.0 * MIN, 170.0 * MIN, false));
        assert!(movie_fits(160.0 * MIN, 170.0 * MIN, false));
        assert!(movie_fits(190.0 * MIN, 170.0 * MIN, false));
        // An extended cut 30% longer passes only when the name says so.
        assert!(!movie_fits(263.0 * MIN, 201.0 * MIN, false));
        assert!(movie_fits(263.0 * MIN, 201.0 * MIN, true));
        // Another film: far shorter, or far longer.
        assert!(!movie_fits(92.0 * MIN, 170.0 * MIN, false));
        assert!(!movie_fits(92.0 * MIN, 170.0 * MIN, true));
        assert!(!movie_fits(150.0 * MIN, 95.0 * MIN, false));
        // A short film: 10 minutes either side at least.
        assert!(movie_fits(12.0 * MIN, 20.0 * MIN, false));
        assert!(!movie_fits(9.0 * MIN, 20.0 * MIN, false));
    }

    #[test]
    fn episodes_get_a_third_or_eight_minutes() {
        assert!(episode_fits(42.0 * MIN, 60.0 * MIN), "a 60-minute slot");
        assert!(episode_fits(23.5 * MIN, 24.0 * MIN));
        assert!(episode_fits(16.5 * MIN, 24.0 * MIN));
        assert!(!episode_fits(2.0 * MIN, 24.0 * MIN));
        assert!(
            !episode_fits(100.0 * MIN, 45.0 * MIN),
            "a film, not an episode"
        );
    }

    #[test]
    fn longer_cuts_are_read_from_the_name() {
        for name in [
            "Some.Movie.2001.EXTENDED.1080p.BluRay.x264-GRP",
            "Some Movie 2001 Directors Cut 2160p",
            "Some.Movie.2001.Director's.Cut.1080p",
            "Some.Movie.1979.Final.Cut.REMASTERED.1080p",
        ] {
            assert!(LONGER_CUT.is_match(name), "{name}");
        }
        assert!(!LONGER_CUT.is_match("Some.Movie.2024.1080p.WEBRip.x265-GRP"));
    }

    #[tokio::test]
    async fn files_numbered_from_the_first_episode_are_checked_as_theirs() {
        let pool = crate::db::open_in_memory().await;
        crate::episode_order::testing::some_anime_in_seasons(&pool).await;
        sqlx::query(
            "UPDATE tmdb_episodes SET runtime_minutes = 24;
             INSERT INTO wanted_series (id, tvdb_id, tmdb_id, title, monitored, series_type,
                     source, added_at)
                 VALUES (1, 200, 100, 'Some Anime', 1, 'anime', 'sonarr', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        // The 29th and 30th episodes are the group's S02E05 and S02E06; it has no 99th.
        let (five, six, none) = (
            "[Grp] Some Anime - 29 (1080p).mkv",
            "[Grp] Some Anime - 30 (1080p).mkv",
            "[Grp] Some Anime - 99 (1080p).mkv",
        );
        let files: Vec<serde_json::Value> = [five, six, none]
            .iter()
            .map(|name| serde_json::json!({ "path": format!("Pack/{name}"), "size": 1 }))
            .collect();
        let row = Row {
            title: "Some.Anime.S02.1080p.BluRay.x264-GRP".into(),
            wanted_movie_id: None,
            wanted_series_id: Some(1),
            season: Some(2),
            episode: None,
            wanted_album_id: None,
            save_path: None,
            files: Some(serde_json::to_string(&files).unwrap()),
            attempts: 0,
            episodes: Some("[5, 6]".into()),
        };
        let Some(Expected::Episodes {
            season,
            runtimes,
            release,
            numbered,
        }) = expected(&pool, &row).await.unwrap()
        else {
            panic!("episodes are expected");
        };
        let judged = |durations: &[(&str, f64)]| {
            episodes_match(durations, season, &runtimes, &release, &numbered)
        };
        assert_eq!(judged(&[(five, 24.0 * MIN), (six, 23.0 * MIN)]), Ok(()));
        assert_eq!(
            judged(&[(five, 24.0 * MIN), (six, 5.0 * MIN)]),
            Err(Stop::NotTheTitle(format!(
                "{six} runs 5 m; episode 6 runs 24 m"
            )))
        );
        assert_eq!(
            judged(&[(none, 24.0 * MIN)]),
            Err(Stop::NotTheTitle(format!(
                "{none} is numbered from the first episode, and which episode of season 2 that \
                 is can't be told, so it can't be checked"
            )))
        );
    }

    #[test]
    fn a_lone_video_named_as_another_episode_is_held_back() {
        let runtimes: HashMap<i64, f64> = [(5, 24.0 * MIN), (6, 24.0 * MIN)].into();
        let judged = |file: &str, release: &str| {
            let release = release::parse(release).episodes;
            episodes_match(
                &[(file, 24.0 * MIN)],
                1,
                &runtimes,
                &release,
                &HashMap::new(),
            )
        };
        for (file, release) in [
            ("Show.S01E06.mkv", "Show.S01E05.1080p-GRP"),
            ("Show.S02E05.mkv", "Show.S01E05.1080p-GRP"),
        ] {
            let held = judged(file, release);
            assert!(
                matches!(held, Err(Stop::NotTheTitle(_))),
                "{file}: {held:?}"
            );
        }
        for (file, release) in [
            ("Show.S01E05.mkv", "Show.S01E05.1080p-GRP"),
            ("Show.S01E05.mkv", "Show.S01E05E06.1080p-GRP"),
            ("Show.S01E06.mkv", "Show.S01.1080p-GRP"),
            ("a8f7d9e0.mkv", "Show.S01E05.1080p-GRP"),
        ] {
            assert_eq!(judged(file, release), Ok(()), "{file}");
        }
    }

    #[test]
    fn running_times_read_plainly() {
        assert_eq!(running_time(10_200.0), "2 h 50 m");
        assert_eq!(running_time(5_520.0), "1 h 32 m");
        assert_eq!(running_time(2_520.0), "42 m");
        assert_eq!(running_time(12.4), "12 s");
    }
}
