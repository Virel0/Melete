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

/// The seasons a file's folders name ("Season 2", "S02", "[Group] Show S2 [BD]"), each once; a
/// folder naming several ("Show S01+02") names none of them.
pub(super) fn folder_seasons(folders: &[&str]) -> Vec<i64> {
    use crate::release::Episodes;
    let mut seasons: Vec<i64> = folders
        .iter()
        .filter_map(|folder| match crate::release::parse(folder).episodes {
            Episodes::Seasons(seasons) => match seasons.as_slice() {
                &[one] => Some(one),
                _ => None,
            },
            Episodes::Standard { season, .. } => Some(season),
            _ => None,
        })
        .collect();
    seasons.sort_unstable();
    seasons.dedup();
    seasons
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
