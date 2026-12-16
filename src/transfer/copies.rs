//! One copy of each episode from a pack taken for its season: a pack carrying an episode twice
//! (a Blu-ray copy and a web copy, each in a folder of its own) brings home the larger copy and
//! what sits with it, rather than both, or neither for their names clashing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use super::*;

/// A season and the episodes of it a file is.
pub(super) type Episode = (i64, Vec<i64>);

/// Folders a pack keeps its specials in: what's in them is numbered apart from the seasons'
/// episodes, so a number in a name there is never a season's episode.
const SPECIALS: &[&str] = &[
    "specials",
    "special",
    "sp",
    "sps",
    "ova",
    "ovas",
    "oad",
    "oads",
    "season 0",
    "season 00",
    "s0",
    "s00",
];

/// Whether any of a download's folders holds specials ([`SPECIALS`]).
pub(super) fn in_specials_folder(folders: &[&str]) -> bool {
    folders
        .iter()
        .any(|folder| SPECIALS.contains(&folder.trim().to_lowercase().as_str()))
}

/// Which season a file's folders say it is.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SeasonFolder {
    /// None of them names one season.
    Unnamed,
    /// `season`, named by the folder `depth` deep (and maybe by folders above it too).
    Named { season: i64, depth: usize },
    /// Two of them name different seasons.
    Clashing,
}

/// Which season a file's folders name ("Season 2", "S02", "[Group] Show S2 [BD]"); a folder
/// naming several ("Show S01+02") names none of them.
pub(super) fn season_folder(folders: &[&str]) -> SeasonFolder {
    use crate::release::Episodes;
    let mut found = SeasonFolder::Unnamed;
    for (i, folder) in folders.iter().enumerate() {
        let season = match crate::release::parse(folder).episodes {
            Episodes::Seasons(seasons) => match seasons.as_slice() {
                &[one] => one,
                _ => continue,
            },
            Episodes::Standard { season, .. } | Episodes::SeasonPart { season, .. } => season,
            _ => continue,
        };
        found = match found {
            SeasonFolder::Named { season: known, .. } if known != season => {
                return SeasonFolder::Clashing;
            }
            _ => SeasonFolder::Named {
                season,
                depth: i + 1,
            },
        };
    }
    found
}

/// How a season's folder numbers its episodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Numbering {
    /// From the season's own first episode: 05 is the season's fifth.
    InSeason,
    /// From the series' first episode, as the order it follows maps them.
    FromFirst,
}

/// Why a season's folder's numbering can't be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unclear {
    /// Its numbers fit both, as different episodes.
    Both,
    /// Its numbers fit neither.
    Neither,
}

/// The episodes of `season` that numbers counted from the series' first episode are, by
/// `order`; None when any of them isn't one of that season's.
pub(super) fn from_first(order: &[(i64, i64)], season: i64, numbers: &[i64]) -> Option<Vec<i64>> {
    numbers
        .iter()
        .map(|&n| {
            let &(s, e) = usize::try_from(n - 1).ok().and_then(|i| order.get(i))?;
            (s == season).then_some(e)
        })
        .collect()
}

/// How a folder of `season` numbers its episodes, from every number its videos carry, by
/// exact fit to `order`: its own numbering when each is one of the season's episodes, the
/// series' when each counted from the first episode falls in the season. Only one fitting, or
/// both giving the same episodes, tells; otherwise nothing is guessed.
pub(super) fn numbering(
    order: &[(i64, i64)],
    season: i64,
    numbers: &[i64],
) -> Result<Numbering, Unclear> {
    let in_season = numbers.iter().all(|&n| order.contains(&(season, n)));
    match (in_season, from_first(order, season, numbers)) {
        (true, Some(mapped)) if mapped != numbers => Err(Unclear::Both),
        (true, _) => Ok(Numbering::InSeason),
        (false, Some(_)) => Ok(Numbering::FromFirst),
        (false, None) => Err(Unclear::Neither),
    }
}

/// Of the files a pack holds (each by its place in `paths`, with the episode it is), the ones
/// brought home: of an episode several videos are, the largest (the first listed, of copies as
/// large), with the files of that episode beside it; a subtitle of it nearer another copy (in
/// that copy's folder, or one below) stays behind. Every other file held comes home.
pub(super) fn one_each(
    paths: &[(&TorrentFile, Vec<&str>)],
    held: Vec<(usize, Episode)>,
) -> HashSet<usize> {
    let mut videos: BTreeMap<&Episode, Vec<usize>> = BTreeMap::new();
    for (i, episode) in &held {
        if has_extension(&paths[*i].0.path, VIDEO) {
            videos.entry(episode).or_default().push(*i);
        }
    }
    let kept = |i: usize, episode: &Episode| {
        let Some(copies) = videos.get(episode).filter(|c| c.len() > 1) else {
            return true;
        };
        let largest = copies
            .iter()
            .copied()
            .max_by_key(|&c| (paths[c].0.size, Reverse(c)));
        if copies.contains(&i) {
            return Some(i) == largest;
        }
        nearest(paths, copies, i).is_none_or(|n| largest.is_some_and(|l| n.contains(&l)))
    };
    held.iter()
        .filter(|(i, episode)| kept(*i, episode))
        .map(|(i, _)| *i)
        .collect()
}

/// The copies whose folder holds file `i` most closely (the deepest of those whose folder it's
/// in, or one below); None when it's in none of theirs.
fn nearest(paths: &[(&TorrentFile, Vec<&str>)], copies: &[usize], i: usize) -> Option<Vec<usize>> {
    let folder = |c: usize| &paths[c].1[..paths[c].1.len() - 1];
    let file = folder(i);
    let around: Vec<usize> = copies
        .iter()
        .copied()
        .filter(|&c| file.starts_with(folder(c)))
        .collect();
    let deepest = around.iter().map(|&c| folder(c).len()).max()?;
    Some(
        around
            .into_iter()
            .filter(|&c| folder(c).len() == deepest)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A series' order: `counts[i]` episodes in season i + 1.
    fn order(counts: &[i64]) -> Vec<(i64, i64)> {
        (1..)
            .zip(counts)
            .flat_map(|(season, &count)| (1..=count).map(move |e| (season, e)))
            .collect()
    }

    #[test]
    fn a_season_folder_numbered_from_its_own_first_episode() {
        // Season 2's 11 can't be counted from the series' first: those are season 1's.
        let order = order(&[24, 11]);
        let numbers: Vec<i64> = (1..=11).collect();
        assert_eq!(numbering(&order, 2, &numbers), Ok(Numbering::InSeason));
        // Season 1's fit both, as the same episodes.
        let numbers: Vec<i64> = (1..=24).collect();
        assert_eq!(numbering(&order, 1, &numbers), Ok(Numbering::InSeason));
    }

    #[test]
    fn a_season_folder_numbered_from_the_series_first_episode() {
        let order = order(&[12, 12]);
        let numbers: Vec<i64> = (13..=24).collect();
        assert_eq!(numbering(&order, 2, &numbers), Ok(Numbering::FromFirst));
        assert_eq!(
            from_first(&order, 2, &numbers),
            Some((1..=12).collect()),
            "13 to 24 are season 2's 1 to 12"
        );
    }

    #[test]
    fn a_season_folder_whose_numbers_fit_both_or_neither_is_unclear() {
        // 13 to 24 are season 2's own 13 to 24, or its 1 to 12 counted from the first.
        let numbers: Vec<i64> = (13..=24).collect();
        assert_eq!(
            numbering(&order(&[12, 24]), 2, &numbers),
            Err(Unclear::Both)
        );
        // Past season 2's own, and past the series' end.
        let numbers: Vec<i64> = (30..=32).collect();
        assert_eq!(
            numbering(&order(&[12, 12]), 2, &numbers),
            Err(Unclear::Neither)
        );
        // Nothing to map them with.
        assert_eq!(numbering(&[], 2, &[1]), Err(Unclear::Neither));
    }

    #[test]
    fn the_deepest_folder_naming_one_season_is_the_files() {
        assert_eq!(
            season_folder(&["Show S01+02", "Season 2"]),
            SeasonFolder::Named {
                season: 2,
                depth: 2
            }
        );
        assert_eq!(
            season_folder(&["[Group] Show S2 [BD]", "Subs"]),
            SeasonFolder::Named {
                season: 2,
                depth: 1
            }
        );
        assert_eq!(
            season_folder(&["Show S01+02", "Show Stone Wars"]),
            SeasonFolder::Unnamed
        );
        assert_eq!(
            season_folder(&["Show S1", "Season 2"]),
            SeasonFolder::Clashing
        );
    }
}
