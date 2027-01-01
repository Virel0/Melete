//! One advisory window per selector. A later range, even from another
//! player, invalidates both old observations and outstanding checks.
use super::*;
use axum::http::Method;
use std::{ops::Range, sync::Mutex};

#[derive(Clone, Default)]
pub(super) struct Gap {
    state: Arc<Mutex<State>>,
    generation: u64,
}

#[derive(Default)]
struct State {
    generation: u64,
    pending: Option<Window>,
}

struct Window {
    at: Instant,
    pieces: Range<usize>,
    checks: u8,
}

impl Gap {
    // Called on the request's copy of the selector, before network work.
    pub(super) fn begin(&mut self) {
        let mut state = self.state.lock().expect("preview gap");
        state.pending = None;
        state.generation = state.generation.wrapping_add(1);
        self.generation = state.generation;
    }

    pub(super) fn record(&self, pieces: Range<usize>) {
        let mut state = self.state.lock().expect("preview gap");
        if self.generation == state.generation {
            state.pending = Some(Window {
                at: Instant::now(),
                pieces,
                checks: 0,
            });
        }
    }

    pub(super) fn probe(&mut self, request: &Request) -> Option<Range<usize>> {
        if request.method() != Method::HEAD
            || request.uri().query().is_some()
            || request.headers().contains_key(header::RANGE)
            || request.headers().get("x-melete-check-gap")?.as_bytes() != b"1"
        {
            return None;
        }
        let mut state = self.state.lock().expect("preview gap");
        self.generation = state.generation;
        let window = state.pending.as_mut()?;
        if window.checks >= 2 || window.at.elapsed() >= Duration::from_secs(20) {
            state.pending = None;
            return None;
        }
        window.checks += 1;
        Some(window.pieces.clone())
    }

    /// A verified read can stall before it records a gap. Only the latest
    /// direct GET on this selector may request deadlines for its position.
    pub(super) fn latest_read(&self) -> bool {
        self.state.lock().expect("preview gap").generation == self.generation
    }

    pub(super) fn current(&self) -> bool {
        let state = self.state.lock().expect("preview gap");
        state.generation == self.generation
            && state
                .pending
                .as_ref()
                .is_some_and(|w| w.at.elapsed() < Duration::from_secs(20))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_get_supersedes_old_reads_and_probes() {
        let request = Request::builder()
            .method("HEAD")
            .header("X-Melete-Check-Gap", "1")
            .body(axum::body::Body::empty())
            .unwrap();
        let mut old = Gap::default();
        let mut new = old.clone();
        old.begin();
        assert!(old.latest_read());
        old.record(5..7);
        assert_eq!(old.probe(&request), Some(5..7));
        new.begin();
        assert!(!old.current());
        assert!(!old.latest_read());
        assert!(new.latest_read());
        old.record(5..7);
        assert!(new.probe(&request).is_none());
        new.record(9..10);
        assert_eq!(new.probe(&request), Some(9..10));
        assert_eq!(new.probe(&request), Some(9..10));
        assert!(new.probe(&request).is_none());
        new.record(9..10);
        new.state.lock().unwrap().pending.as_mut().unwrap().at -= Duration::from_secs(20);
        assert!(!new.current());
        assert!(new.probe(&request).is_none());
    }
}
