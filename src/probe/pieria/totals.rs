//! Local, cumulative counts. The caller cannot pass file names, links, user
//! identifiers, tags, helper output or free-form errors to the reporter.
use super::Failure;
use std::sync::{Mutex, PoisonError};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Job {
    Probe,
    Playlist,
    Preparation,
    Segment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Used,
    Bypassed,
    Busy,
    Read,
    Unavailable,
    TimedOut,
    Declined,
    Invalid,
}

impl From<Failure> for Outcome {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unavailable | Failure::OtherExit => Self::Unavailable,
            Failure::TimedOut => Self::TimedOut,
            Failure::Read => Self::Read,
            Failure::Unsupported | Failure::Rejected => Self::Declined,
            Failure::TooLarge | Failure::Invalid => Self::Invalid,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Count {
    total: u64,
    used: u64,
    bypassed: u64,
    busy: u64,
    read: u64,
    unavailable: u64,
    timed_out: u64,
    declined: u64,
    invalid: u64,
}

impl Count {
    fn include(&mut self, outcome: Outcome) -> Option<Self> {
        self.total = self.total.checked_add(1)?;
        let counter = match outcome {
            Outcome::Used => &mut self.used,
            Outcome::Bypassed => &mut self.bypassed,
            Outcome::Busy => &mut self.busy,
            Outcome::Read => &mut self.read,
            Outcome::Unavailable => &mut self.unavailable,
            Outcome::TimedOut => &mut self.timed_out,
            Outcome::Declined => &mut self.declined,
            Outcome::Invalid => &mut self.invalid,
        };
        *counter += 1;
        self.total.is_multiple_of(100).then_some(*self)
    }
}

impl Job {
    pub(crate) fn record(self, outcome: Outcome) {
        use std::sync::LazyLock;
        static PROBE: LazyLock<Mutex<Count>> = LazyLock::new(Default::default);
        static PLAYLIST: LazyLock<Mutex<Count>> = LazyLock::new(Default::default);
        static PREPARATION: LazyLock<Mutex<Count>> = LazyLock::new(Default::default);
        static SEGMENT: LazyLock<Mutex<Count>> = LazyLock::new(Default::default);
        let count = match self {
            Self::Probe => &PROBE,
            Self::Playlist => &PLAYLIST,
            Self::Preparation => &PREPARATION,
            Self::Segment => &SEGMENT,
        };
        self.update(count, outcome);
    }

    fn update(self, count: &Mutex<Count>, outcome: Outcome) {
        let snapshot = count
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .include(outcome);
        if let Some(Count {
            total,
            used,
            bypassed,
            busy,
            read,
            unavailable,
            timed_out,
            declined,
            invalid,
        }) = snapshot
        {
            tracing::info!(parent: None, job = ?self, total, used, bypassed, busy, read, unavailable, timed_out, declined, invalid, "Pieria decisions since startup");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_hundreds_are_reported_and_reasons_add_up() {
        let mut count = Count::default();
        for outcome in [
            Outcome::Bypassed,
            Outcome::Busy,
            Failure::Read.into(),
            Failure::TimedOut.into(),
            Failure::Unavailable.into(),
            Failure::OtherExit.into(),
            Failure::Invalid.into(),
            Failure::TooLarge.into(),
            Failure::Rejected.into(),
            Failure::Unsupported.into(),
        ] {
            assert!(count.include(outcome).is_none());
        }
        for total in 11..=200 {
            let snapshot = count.include(Outcome::Used);
            assert_eq!(snapshot.is_some(), total % 100 == 0);
            if let Some(c) = snapshot {
                assert_eq!((c.total, c.used), (total, total - 10));
                assert_eq!((c.bypassed, c.busy, c.read, c.timed_out), (1, 1, 1, 1));
                assert_eq!((c.unavailable, c.declined, c.invalid), (2, 2, 2));
            }
        }
    }

    #[test]
    fn reports_only_fixed_fields_outside_the_request_span() {
        let output = std::sync::Arc::new(Mutex::new(Vec::<u8>::new()));
        struct Writer(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Writer {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sink = output.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || Writer(sink.clone()))
            .without_time()
            .with_ansi(false)
            .with_target(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let _span = tracing::info_span!("request", name = "secret-film").entered();
            let count = Mutex::new(Count::default());
            for _ in 0..99 {
                Job::Segment.update(&count, Outcome::Used);
            }
            assert!(output.lock().unwrap().is_empty());
            Job::Segment.update(&count, Outcome::Declined);
        });
        let bytes = output.lock().unwrap();
        let report = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(report.lines().count(), 1);
        assert!(!report.contains("secret-film"));
        assert!(report.contains("job=Segment total=100 used=99"));
        assert!(report.contains("declined=1"));
    }

    #[test]
    fn no_counter_wraps() {
        let mut c = Count {
            total: u64::MAX,
            used: u64::MAX,
            ..Default::default()
        };
        assert!(c.include(Outcome::Used).is_none());
        assert_eq!((c.total, c.used), (u64::MAX, u64::MAX));
    }
}
