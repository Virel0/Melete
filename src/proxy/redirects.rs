//! Following redirects: up to a number of them, only to where a service says it may be sent on
//! to and the firewall allows, each noted with its request.

use reqwest::Url;
use reqwest::redirect::Policy;

use crate::outgoing;

/// Follows at most `most` redirects, each only to where `may` says; `elsewhere` is what's said of
/// any other.
pub fn redirects(
    most: usize,
    elsewhere: &'static str,
    may: impl Fn(&Url) -> bool + Send + Sync + 'static,
) -> Policy {
    Policy::custom(move |attempt| {
        // The first of the previous addresses is the request's own.
        if attempt.previous().len() > most {
            attempt.error("too many redirects")
        } else if may(attempt.url()) {
            match outgoing::sent_on(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(refused) => attempt.error(refused),
            }
        } else {
            attempt.error(elsewhere)
        }
    })
}
