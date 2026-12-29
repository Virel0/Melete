//! Short-lived listening cues for one download server. Never sent to the seedbox.
//! A download message can also reach a requester. Keep these out of that field.
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::downloads::Download;

const LIMIT: usize = 32;
const AGE: Duration = Duration::from_secs(24 * 3600);

struct Entry {
    id: i64,
    added: i64,
    at: Instant,
    cue: String,
}

/// Only a download key, a local clock and validated listening suggestions.
#[derive(Default)]
pub(crate) struct Cues(Mutex<VecDeque<Entry>>);

impl Cues {
    /// Replace the previous observation even when the next copy has no cue.
    pub(crate) fn record(&self, id: i64, added: i64, cue: Option<String>) {
        let Ok(mut entries) = self.0.lock() else {
            return;
        };
        entries.retain(|e| e.id != id && e.at.elapsed() < AGE);
        if let Some(cue) = cue {
            if entries.len() == LIMIT {
                entries.pop_front();
            }
            entries.push_back(Entry {
                id,
                added,
                at: Instant::now(),
                cue,
            });
        }
    }

    /// Add recent cues to imported torrents only on the admin list.
    pub(crate) fn attach(&self, rows: &mut [Download]) {
        let Ok(mut entries) = self.0.lock() else {
            return;
        };
        entries.retain(|e| e.at.elapsed() < AGE);
        if entries.is_empty() {
            return;
        }
        for row in rows {
            if row.state == "imported"
                && row.source == "torrent"
                && let Some(entry) = entries
                    .iter()
                    .find(|e| e.id == row.id && e.added == row.added_at)
            {
                row.audio_cue = Some(entry.cue.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_cues_expire_and_cannot_accumulate() {
        let cues = Cues::default();
        for id in 0..=LIMIT {
            cues.record(id as i64, 1, Some("sample".into()));
        }
        {
            let mut entries = cues.0.lock().unwrap();
            assert_eq!(entries.len(), LIMIT);
            assert_eq!(entries[0].id, 1);
            entries[0].at -= AGE;
        }
        cues.attach(&mut []);
        cues.record(2, 2, None);
        assert_eq!(cues.0.lock().unwrap()[0].id, 3);
    }
}
