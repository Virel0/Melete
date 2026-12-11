//! The world's interest in a title, as Make room weighs it from what TMDB's details already gave:
//! how popular it is on TMDB now and how many have voted on it, whether it belongs to a film
//! series (a TMDB collection) someone still using Melete follows, having finished another of its
//! films, and whether a series is still airing. Each keeps a title longer. Nothing is asked of
//! TMDB for it: the figures are those kept when the title's details were fetched.

use super::Facts;

/// TMDB popularity from which a title counts as popular now: the week's most looked-at titles
/// run in the hundreds, an ordinary catalogue title under 20.
const POPULAR: f64 = 50.0;
/// Votes on TMDB from which a title counts as widely known.
const WIDELY_VOTED: i64 = 10_000;
/// TMDB's statuses for a series still airing or yet to.
pub(super) const AIRING: &str = "('Returning Series', 'In Production', 'Planned', 'Pilot')";

/// The facts query's `followed` column for a movie `x` matched to `t`: someone still using
/// Melete finished another film of its collection.
pub(super) const FOLLOWED_MOVIE: &str = "(t.collection_id IS NOT NULL AND EXISTS (
         SELECT 1 FROM tmdb_movies o JOIN movies om ON om.match_tmdb_id = o.tmdb_id
         JOIN media_files mf ON mf.movie_id = om.id
         JOIN playback_progress op ON op.file_id = mf.id
         WHERE o.collection_id = t.collection_id AND om.id != x.id AND op.watched = 1
           AND op.user_id IN (SELECT id FROM active)))";

/// What the world's interest takes from a title's score.
pub(super) fn score(f: &Facts) -> i64 {
    let mut score = 0;
    if f.popularity.is_some_and(|p| p >= POPULAR) || f.tmdb_votes.unwrap_or(0) >= WIDELY_VOTED {
        score -= 10;
    }
    if f.followed {
        score -= 15;
    }
    if f.airing {
        score -= 15;
    }
    score
}
