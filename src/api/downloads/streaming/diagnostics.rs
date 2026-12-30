//! One optional server-side clue for a failed direct preview. Never attach
//! a request span, a location, an upstream error or a playback position.
use super::{ApiError, StatusCode};

/// Keep the vocabulary closed. No variant carries data from the request or server.
#[derive(Debug)]
pub(super) enum Stage {
    Lookup,
    Handshake,
    Session,
    Open,
    OpenTimeout,
    FirstRead,
    ReadTimeout,
    ShortRead,
}

/// Leave the failure detail in a local, explicitly filtered log.
pub(super) fn record(stage: Stage) {
    tracing::debug!(target: "melete::preview", parent: None, ?stage, "direct preview failed");
}

/// Selection can also fail because access changed. Only report an upstream failure.
pub(super) fn lookup(error: &ApiError, direct: bool) {
    if direct && matches!(error, ApiError::Client(StatusCode::BAD_GATEWAY, _)) {
        record(Stage::Lookup);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{missing, unavailable};
    use super::*;
    use crate::logging::{DEFAULT_FILTER, testing::capture};

    #[test]
    fn stages_require_debug_and_exclude_the_ambient_request_span() {
        {
            let log = capture(DEFAULT_FILTER);
            record(Stage::Handshake);
            assert!(log.written.text().is_empty());
        }
        let log = capture("off,melete::preview=debug");
        let span =
            tracing::info_span!(target: "melete::preview", "incoming", uri = "/private-choice");
        assert!(!span.is_disabled());
        span.in_scope(|| {
            record(Stage::Handshake);
            record(Stage::Session);
            record(Stage::OpenTimeout);
            lookup(&missing(), true);
            lookup(&unavailable(), false);
        });
        let text = log.written.text();
        assert_eq!(text.lines().count(), 3);
        for stage in ["Handshake", "Session", "OpenTimeout"] {
            assert!(text.contains(&format!("stage={stage}")));
        }
        assert!(!text.contains("/private-choice") && !text.contains("incoming"));
    }
}
