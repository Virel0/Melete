//! Deluge can starve its own edge preference when sequential mode starts immediately.
//! A single switch for a new public watch ticket needs no playhead or plugin.
use super::*;
use crate::downloads::Stream;

pub(crate) struct EdgeStart {
    daemon: [u8; 32],
    identity: Option<(f64, u8)>,
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(flatten)]
    watch: WatchStatus,
    time_added: f64,
    label: String,
    move_completed: bool,
    sequential_download: bool,
    prioritize_first_last_pieces: bool,
}

impl EdgeStart {
    fn ready(&mut self, stream: &Stream, mut rows: Value, last_poll: bool) -> Option<bool> {
        let rows = rows.as_object_mut()?;
        if rows.len() != 1 {
            return None;
        }
        let s: Snapshot = serde_json::from_value(rows.remove(&stream.hash)?).ok()?;
        let w = s.watch;
        let m = &stream.manifest;
        let (index, first, last) = m.edge_pieces()?;
        // Deluge can report normal priority as 1 or 4. Require a single
        // uniform value and pin it alongside the original addition time.
        let priority = *w.file_priorities.first()?;
        let identity = (s.time_added, priority);
        if !matches!(priority, 1 | 4)
            || s.time_added <= 0.
            || self.identity.is_some_and(|original| original != identity)
            || !s.label.is_empty()
            || s.move_completed
            || s.sequential_download
            || !s.prioritize_first_last_pieces
            || w.save_path != stream.folder
            || w.file_priorities.len() != m.count()
            || w.files.len() != m.count()
            || !w.files.iter().enumerate().all(|(i, f)| {
                i == f.index && m.matches(i, &f.path, f.size) && w.file_priorities[i] == priority
            })
        {
            return None;
        }
        self.identity = Some(identity);
        // Fresh additions may still be checking. No changes until downloading.
        if !w.is_finished && !last_poll && matches!(w.state.as_str(), "Checking" | "Queued") {
            return Some(false);
        }
        if !w.schedulable(index) {
            return None;
        }
        let map = w.pieces.as_ref()?.as_array()?;
        if map.len() != m.public_piece_count()?
            || !map.iter().all(|n| matches!(n.as_u64(), Some(0..=3)))
        {
            return None;
        }
        Some(
            first
                .chain(last)
                .all(|i| map.get(i).and_then(Value::as_u64) == Some(3)),
        )
    }
}

impl Client {
    /// An ambiguous or unreachable daemon leaves normal sequential submission intact.
    pub(crate) async fn prepare_edges(&self, stream: &Stream) -> Option<EdgeStart> {
        if !self.previews || !self.edge_start || self.playhead {
            return None;
        }
        stream.manifest.edge_pieces()?;
        let session = self.session.try_lock().ok()?;
        let hosts = tokio::time::timeout(
            Duration::from_secs(2),
            self.raw(Some(session.as_deref()?), "web.get_hosts", json!([])),
        )
        .await
        .ok()?
        .ok()?
        .0;
        Some(EdgeStart {
            daemon: cleanup::daemon(hosts)?,
            identity: None,
        })
    }

    /// Keep the checks and single update on one existing session. Never reconnect
    /// or replay if the reply is lost. Only an incomplete file can be switched.
    pub(crate) async fn poll_edges(
        &self,
        plan: &mut EdgeStart,
        stream: &Stream,
        last: bool,
        authorized: impl Future<Output = bool>,
    ) -> Option<()> {
        let session = self.session.lock().await;
        let cookie = Some(session.as_deref()?);
        let hosts = self.raw(cookie, "web.get_hosts", json!([])).await.ok()?.0;
        if cleanup::daemon(hosts)? != plan.daemon {
            return None;
        }
        let params = json!([{"id":[stream.hash]},[
            "save_path","files","file_progress","file_priorities","state","is_finished",
            "pieces","time_added","label","move_completed","sequential_download",
            "prioritize_first_last_pieces"
        ]]);
        let rows = self
            .raw(cookie, "core.get_torrents_status", params)
            .await
            .ok()?
            .0;
        if !plan.ready(stream, rows, last)? && !last {
            return Some(());
        }
        if authorized.await {
            let _ = self
                .raw(
                    cookie,
                    "core.set_torrent_options",
                    json!([[stream.hash],{"sequential_download":true}]),
                )
                .await;
        }
        None
    }
}
