//! Who watches a title, as Make room weighs it: how many people still using Melete finished it,
//! whether any of them watched it more than once, and whether everyone who did has stopped
//! using Melete. A title only people who've gone ever watched counts as watched by no one.
//!
//! Someone still uses Melete when their account is newer than [`GONE_DAYS`], or they signed in,
//! used an API key or played anything within that time.

use super::{DAY, Facts};

/// Days without signing in or playing anything after which someone counts as no longer using
/// Melete.
pub(super) const GONE_DAYS: i64 = 180;

/// A CTE naming the users still using Melete (`active (id)`), as of `?2`, the start of
/// [`GONE_DAYS`] ago; prefixed to the facts query with a comma after it.
pub(super) const ACTIVE: &str = "active (id) AS (
    SELECT u.id FROM users u
    WHERE u.created_at >= ?2
       OR EXISTS (SELECT 1 FROM tokens k WHERE k.user_id = u.id
           AND coalesce(k.last_used_at, k.created_at) >= ?2)
       OR EXISTS (SELECT 1 FROM playback_progress p WHERE p.user_id = u.id
           AND p.updated_at >= ?2)
)";

/// The facts query's columns for a title `x`'s viewers, over its `files`: watchers who've gone,
/// and whether anyone still here finished one of its files more than once.
pub(super) const COLUMNS: &str = "(SELECT count(DISTINCT pp.user_id) FROM playback_progress pp
         JOIN files fi ON fi.id = pp.file_id
         WHERE fi.title_id = x.id AND pp.watched = 1
           AND pp.user_id NOT IN (SELECT id FROM active)) AS gone_watchers,
     EXISTS (SELECT 1 FROM playback_progress pp JOIN files fi ON fi.id = pp.file_id
         WHERE fi.title_id = x.id AND pp.play_count >= 2
           AND pp.user_id IN (SELECT id FROM active)) AS rewatched";

/// When someone who last used Melete before this counts as gone, at `now`.
pub(super) fn gone_before(now: i64) -> i64 {
    now - GONE_DAYS * DAY
}

/// People still using Melete who finished the title.
pub(super) fn staying(f: &Facts) -> i64 {
    (f.watchers - f.gone_watchers).max(0)
}

/// What who watches a title adds to its score, and why: everyone who watched it has gone adds;
/// several people still here who watched it, or one who watched it again, take away.
pub(super) fn score(f: &Facts, reasons: &mut Vec<&'static str>) -> i64 {
    let mut score = 0;
    if f.watchers > 0 && staying(f) == 0 {
        score += 20;
        reasons.push("watchers_left");
    }
    if staying(f) >= 2 {
        score -= 10;
    }
    if f.rewatched {
        score -= 15;
    }
    score
}
