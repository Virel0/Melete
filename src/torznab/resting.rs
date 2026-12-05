//! Indexers that answered 429 (too many requests) are left alone for as long as they ask, by
//! every search and RSS sync in this process: `Retry-After`'s seconds, or [`DEFAULT`] when it
//! gives none (or a date), never under [`SHORTEST`] or over [`LONGEST`]. Each indexer is known by
//! its URL. Kept in memory, as clients are made in many places: after a restart an indexer is
//! asked once more, and says again if it still wants a rest.

use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Client, Endpoint, Error, Item, Kind};

impl Client {
    /// Searches an indexer of any kind with Torznab's parameters, mapped onto its own: for The
    /// Pirate Bay `q` or `imdbid`, for Nyaa `q` (titles only: fansubs don't name episodes as
    /// S01E05). Without either, its newest releases. Only `cat`'s kinds of release come back.
    /// An indexer that answered 429 isn't asked again until its rest is over.
    pub async fn search_as(
        &self,
        kind: Kind,
        endpoint: &Endpoint<'_>,
        params: &[(&str, &str)],
    ) -> Result<Vec<Item>, Error> {
        if let Some(left) = left(endpoint.url) {
            return Err(Error::Resting { left });
        }
        let answer = self.search_kind(kind, endpoint, params).await;
        if let Err(Error::Limited { wait }) = &answer {
            rest(endpoint.url, *wait);
        }
        answer
    }
}

/// [`Error::Limited`] in words.
pub(super) fn say_limited(f: &mut fmt::Formatter<'_>, wait: Duration) -> fmt::Result {
    write!(
        f,
        "the indexer answered 429 (too many requests); it isn't asked again for {}",
        words(wait)
    )
}

/// [`Error::Resting`] in words.
pub(super) fn say_resting(f: &mut fmt::Formatter<'_>, left: Duration) -> fmt::Result {
    write!(
        f,
        "not asked: the indexer answered 429 (too many requests) a short while ago; it's asked \
         again in {}",
        words(left)
    )
}

/// How long an indexer that gives no `Retry-After` is left alone: under the RSS sync's 15
/// minutes, so the next sync asks it again.
pub(super) const DEFAULT: Duration = Duration::from_secs(10 * 60);
const SHORTEST: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);

/// Each resting indexer's URL, with when it may be asked again.
static RESTING: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

/// How long an indexer asks to be left alone, from its `Retry-After` header.
pub(super) fn wait(retry_after: Option<&str>) -> Duration {
    retry_after
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(DEFAULT, Duration::from_secs)
        .clamp(SHORTEST, LONGEST)
}

/// The key an indexer is known by: its URL, without a trailing slash.
fn key(url: &str) -> &str {
    url.trim_end_matches('/')
}

/// Leaves the indexer at `url` alone for `wait` from now.
pub(super) fn rest(url: &str, wait: Duration) {
    RESTING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key(url).to_owned(), Instant::now() + wait);
}

/// How long the indexer at `url` is still left alone; None when it may be asked.
pub(super) fn left(url: &str) -> Option<Duration> {
    let mut resting = RESTING.lock().unwrap_or_else(PoisonError::into_inner);
    let until = *resting.get(key(url))?;
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        resting.remove(key(url));
        return None;
    }
    Some(left)
}

/// A rest's length in words, rounded up: "1 minute", "45 minutes", "3 hours".
pub(super) fn words(length: Duration) -> String {
    match length.as_secs().div_ceil(60) {
        0 | 1 => "1 minute".to_owned(),
        minutes if minutes < 120 => format!("{minutes} minutes"),
        minutes => format!("{} hours", minutes.div_ceil(60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_retry_after_s_seconds_within_bounds_else_ten_minutes() {
        assert_eq!(wait(Some("300")), Duration::from_secs(300));
        assert_eq!(wait(Some(" 120 ")), Duration::from_secs(120));
        assert_eq!(wait(None), DEFAULT);
        // A date, or nonsense: the default.
        assert_eq!(wait(Some("Wed, 21 Oct 2026 07:28:00 GMT")), DEFAULT);
        assert_eq!(wait(Some("soon")), DEFAULT);
        // Never under a minute nor over a day.
        assert_eq!(wait(Some("0")), Duration::from_secs(60));
        assert_eq!(wait(Some("999999999")), Duration::from_secs(24 * 60 * 60));
    }

    #[test]
    fn a_rest_runs_out_and_is_known_with_or_without_a_trailing_slash() {
        let url = "http://resting.test/one/";
        assert_eq!(left(url), None);
        rest(url, Duration::from_secs(600));
        let still = left("http://resting.test/one").unwrap();
        assert!(still > Duration::from_secs(590) && still <= Duration::from_secs(600));
        assert_eq!(
            left("http://resting.test/other"),
            None,
            "only that indexer rests"
        );
        rest(url, Duration::ZERO);
        assert_eq!(left(url), None, "a rest that has run out is over");
    }

    #[test]
    fn a_rest_is_said_in_minutes_or_hours_rounded_up() {
        assert_eq!(words(Duration::from_secs(1)), "1 minute");
        assert_eq!(words(Duration::from_secs(61)), "2 minutes");
        assert_eq!(words(Duration::from_secs(600)), "10 minutes");
        assert_eq!(words(Duration::from_secs(119 * 60)), "119 minutes");
        assert_eq!(words(Duration::from_secs(150 * 60)), "3 hours");
    }
}
