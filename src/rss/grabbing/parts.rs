//! The parts of a season a sync's grab for the season tries: after one part, each other part,
//! and nothing else.

use super::*;

/// Which releases a sync's grab for a season tries, best first. The first [`GRAB_TRIES`] are
/// tried until one is grabbed or refused for good, as for any title. Once a part of the season
/// ("Season 3 Part 2") is grabbed, the rest of the season's parts are tried too, each part until
/// one of it is grabbed or refused for good, up to [`GRAB_TRIES`] each, and nothing else: no
/// second copy of a part, and no pack of the whole season beside a part.
#[derive(Default)]
pub(super) struct Parts {
    /// The parts grabbed, or refused for good, once one is grabbed.
    done: Vec<i64>,
    /// How many releases of each other part were tried.
    tried: Vec<(i64, i64)>,
}

impl Parts {
    /// The part of the season searched for a release is, if it's one.
    pub(super) fn of(target: Target, title: &str) -> Option<i64> {
        match target {
            Target::Series {
                season,
                episode: None,
                ..
            } => packs::part_named(season, title),
            Target::Series { .. } | Target::Movie(_) => None,
        }
    }

    /// Whether the `n`th best release, part `part` of the season if it's one, is tried.
    pub(super) fn tries(&mut self, n: usize, part: Option<i64>) -> bool {
        if self.done.is_empty() {
            return n < GRAB_TRIES as usize;
        }
        let Some(part) = part.filter(|p| !self.done.contains(p)) else {
            return false;
        };
        let tried = match self.tried.iter_mut().find(|(p, _)| *p == part) {
            Some((_, tried)) => tried,
            None => {
                self.tried.push((part, 0));
                &mut self.tried.last_mut().expect("just pushed").1
            }
        };
        *tried += 1;
        *tried <= GRAB_TRIES
    }

    /// After a grab ended a try without a retry (`got` it or refused for good): whether the
    /// season's other parts are still tried.
    pub(super) fn done(&mut self, part: Option<i64>, got: bool) -> bool {
        match part {
            Some(part) if got || !self.done.is_empty() => {
                self.done.push(part);
                true
            }
            _ => false,
        }
    }
}
