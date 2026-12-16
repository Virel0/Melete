//! Whether a release or file the feed names is this episode of this series, read from its name
//! as release names are read: the series' title (alone, or with the season's number after it)
//! and the episode's number, in its season or counted from the first. The feed gives no length
//! to check, so the timing fit afterwards is the real proof; this keeps another episode's
//! subtitles from even being tried.

use crate::release::{self, Episodes};
use crate::search::comparable;

use super::Episode;

/// How a name's title stands to the series'.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Titled {
    /// Another title.
    No,
    /// The series' title.
    Plain,
    /// The series' title with this season's number after it ("S2", "Season 2", "2nd Season").
    Season,
}

/// Whether `name` (a release's or a file's) is `episode`.
pub fn names_episode(name: &str, episode: &Episode) -> bool {
    let parsed = release::parse(name);
    let titled = episode
        .titles
        .iter()
        .map(|t| titled(&parsed.title, t, episode.season))
        .find(|t| *t != Titled::No)
        .unwrap_or(Titled::No);
    if titled == Titled::No {
        return false;
    }
    match &parsed.episodes {
        Episodes::Standard { season, episodes } => {
            *season == episode.season && episodes.as_slice() == [episode.episode]
        }
        Episodes::Absolute(numbers) => match numbers.as_slice() {
            // Counted from the first: only without a season named, which counts in that season.
            [n] if Some(*n) == episode.absolute && titled == Titled::Plain => true,
            // Counted in its season: only the first, or one the name says the season of.
            [n] => *n == episode.episode && (episode.season == 1 || titled == Titled::Season),
            _ => false,
        },
        _ => false,
    }
}

/// How `theirs` (a title read from a name) stands to `ours` (the series') in `season`.
fn titled(theirs: &str, ours: &str, season: i64) -> Titled {
    let (theirs, ours) = (comparable(theirs), comparable(ours));
    if ours.is_empty() || theirs.is_empty() {
        return Titled::No;
    }
    if theirs == ours {
        return Titled::Plain;
    }
    let Some(rest) = theirs.strip_prefix(&ours).and_then(|r| r.strip_prefix(' ')) else {
        return Titled::No;
    };
    let ordinal = match season % 10 {
        1 if season % 100 != 11 => "st",
        2 if season % 100 != 12 => "nd",
        3 if season % 100 != 13 => "rd",
        _ => "th",
    };
    let marks = [
        format!("s{season}"),
        format!("season {season}"),
        format!("{season}{ordinal} season"),
        season.to_string(),
    ];
    if marks.iter().any(|m| m == rest) {
        Titled::Season
    } else {
        Titled::No
    }
}

/// What the feed is searched for, for `episode`: each of its series' titles with the episode's
/// number, and with its number counted from the first when that differs. Only these words leave
/// the server.
pub fn searches(episode: &Episode) -> Vec<String> {
    let mut numbers = vec![episode.episode];
    if let Some(absolute) = episode.absolute.filter(|a| *a != episode.episode) {
        numbers.push(absolute);
    }
    let mut searches = Vec::new();
    for title in &episode.titles {
        for number in &numbers {
            let words = format!("{} {number:02}", title.trim());
            if !searches.contains(&words) {
                searches.push(words);
            }
        }
    }
    searches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(titles: &[&str], season: i64, episode: i64, absolute: Option<i64>) -> Episode {
        Episode {
            file_id: 1,
            size: 1,
            modified_at: 1,
            video: "/path/to/video.mkv".into(),
            titles: titles.iter().map(|t| (*t).to_owned()).collect(),
            season,
            episode,
            absolute,
            probe: serde_json::from_value(serde_json::json!({
                "container": null, "duration_seconds": null, "bit_rate": null,
                "video": [], "audio": [], "subtitles": []
            }))
            .unwrap(),
        }
    }

    #[test]
    fn a_name_is_the_episode_only_with_its_series_and_number() {
        let first = episode(&["Sousou no Frieren", "Frieren"], 1, 3, Some(3));
        assert!(names_episode(
            "[Group] Sousou no Frieren - 03 (1080p) [ABCD1234].mkv",
            &first
        ));
        assert!(names_episode("[Group] Frieren - 03 [1080p]", &first));
        assert!(names_episode("Frieren.S01E03.1080p.WEB-DL.mkv", &first));
        assert!(!names_episode(
            "[Group] Sousou no Frieren - 04 (1080p).mkv",
            &first
        ));
        assert!(!names_episode(
            "[Group] Frieren Movie - 03 (1080p).mkv",
            &first
        ));
        assert!(!names_episode("Frieren.S02E03.1080p.mkv", &first));
        assert!(!names_episode(
            "[Group] Sousou no Frieren - 01-12 (1080p)",
            &first
        ));
        assert!(!names_episode(
            "[Group] Other Show - 03 (1080p).mkv",
            &first
        ));
    }

    #[test]
    fn a_later_seasons_number_counts_only_with_its_season_named_or_counted_from_the_first() {
        let second = episode(&["Frieren"], 2, 3, Some(31));
        assert!(names_episode(
            "[Group] Frieren S2 - 03 (1080p).mkv",
            &second
        ));
        assert!(names_episode(
            "[Group] Frieren 2nd Season - 03 (1080p).mkv",
            &second
        ));
        assert!(names_episode("[Group] Frieren - 31 (1080p).mkv", &second));
        assert!(names_episode("Frieren.S02E03.mkv", &second));
        // Episode 3 of the first season, by name.
        assert!(!names_episode("[Group] Frieren - 03 (1080p).mkv", &second));
        assert!(!names_episode(
            "[Group] Frieren S3 - 03 (1080p).mkv",
            &second
        ));
        // With its season named, a number is counted in that season: S2 - 13 is the season's
        // thirteenth, never the first of the second season counted from the first.
        let opening = episode(&["Frieren"], 2, 1, Some(13));
        assert!(!names_episode(
            "[Group] Frieren S2 - 13 (1080p).mkv",
            &opening
        ));
        for name in [
            "[Group] Frieren Season 2 - 13 (1080p).mkv",
            "[Group] Frieren 2nd Season - 13 (1080p).mkv",
            "[Group] Frieren 2 - 13 (1080p).mkv",
        ] {
            assert!(!names_episode(name, &opening), "{name}");
        }
        assert!(names_episode("[Group] Frieren - 13 (1080p).mkv", &opening));
        assert!(names_episode(
            "[Group] Frieren S2 - 01 (1080p).mkv",
            &opening
        ));
    }

    #[test]
    fn searches_send_only_the_title_and_the_number() {
        let second = episode(&["Frieren", "Sousou no Frieren"], 2, 3, Some(31));
        assert_eq!(
            searches(&second),
            [
                "Frieren 03",
                "Frieren 31",
                "Sousou no Frieren 03",
                "Sousou no Frieren 31"
            ]
        );
        assert_eq!(
            searches(&episode(&["Frieren"], 1, 3, Some(3))),
            ["Frieren 03"]
        );
    }
}
