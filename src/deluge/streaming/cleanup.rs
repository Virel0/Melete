//! The ticket proves which fresh destination and manifest Melete submitted.
//! Bind them to the exact Deluge addition. Never adopt a replacement.
use super::*;
use crate::downloads::{Clearing, Stream};
use std::path::Path;

pub(crate) struct Identity {
    added: f64,
    daemon: [u8; 32],
}

// The web UI can switch daemons. Allow only one configured host and keep
// just a digest of its id, address, port and user for this ticket.
pub(in crate::deluge) fn daemon(hosts: Value) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let [host] = hosts.as_array()?.as_slice() else {
        return None;
    };
    let [id, address, port, user] = host.as_array()?.as_slice() else {
        return None;
    };
    if !(1..=65535).contains(&port.as_u64()?)
        || [id, address, user]
            .iter()
            .any(|v| v.as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return None;
    }
    Some(Sha256::digest(host.to_string().as_bytes()).into())
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(flatten)]
    watch: WatchStatus,
    time_added: f64,
    label: String,
    move_completed: bool,
    progress: f64,
    ratio: f64,
    seeding_time: i64,
    stop_at_ratio: bool,
    stop_ratio: f64,
}

fn request(hash: &str) -> Value {
    json!([{"id":[hash]},["save_path","files","file_progress","file_priorities",
        "state","is_finished","time_added","label","move_completed","progress",
        "ratio","seeding_time","stop_at_ratio","stop_ratio"]])
}

fn snapshot(mut rows: Value, stream: &Stream) -> Option<Snapshot> {
    let rows = rows.as_object_mut()?;
    if rows.len() != 1 || !is_hash(&stream.hash) {
        return None;
    }
    let s: Snapshot = serde_json::from_value(rows.remove(&stream.hash)?).ok()?;
    let w = &s.watch;
    if s.time_added <= 0.0
        || s.move_completed
        || !s.label.is_empty()
        || w.save_path != stream.folder
        || !(1..=256).contains(&w.files.len())
        || w.files.len() != stream.manifest.count()
        || !w.files.iter().enumerate().all(|(i, file)| {
            i == file.index
                && stream.manifest.selectable(i)
                && stream.manifest.matches(i, &file.path, file.size)
        })
    {
        return None;
    }
    Some(s)
}

impl Snapshot {
    fn ready(&self, original: &Identity, wait: Clearing) -> bool {
        let w = &self.watch;
        self.time_added == original.added
            && w.state == "Seeding"
            && self.progress == 100.0
            && w.file_progress.len() == w.files.len()
            && w.file_priorities.len() == w.files.len()
            && (0..w.files.len()).all(|i| w.complete(i))
            && self.seeding_time >= 0
            && self.ratio >= 0.0
            && (!self.stop_at_ratio || (self.stop_ratio >= 0.0 && self.ratio >= self.stop_ratio))
            && wait.reached(self.ratio, self.seeding_time)
    }
}

pub(in crate::deluge) fn checked_path<'a>(key: &str, path: &'a str) -> Option<&'a str> {
    let path = path.trim_end_matches('/');
    (is_hash(key)
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .strip_prefix('/')
            .is_some_and(|p| p.split('/').all(|n| !matches!(n, "" | "." | ".."))))
    .then_some(path)
}

// Ask only for save paths, never another torrent's name, files or tracker.
fn isolated(rows: &Value, stream: &Stream) -> bool {
    let Some(paths) = rows.as_object() else {
        return false;
    };
    paths.contains_key(&stream.hash)
        && paths.iter().all(|(key, row)| {
            let Some(path) = row["save_path"].as_str() else {
                return false;
            };
            if key == &stream.hash {
                return path == stream.folder;
            }
            let Some(path) = checked_path(key, path) else {
                return false;
            };
            !key.eq_ignore_ascii_case(&stream.hash)
                && !Path::new(path).starts_with(&stream.folder)
                && !Path::new(&stream.folder).starts_with(path)
        })
}

impl Client {
    async fn snapshot(&self, stream: &Stream) -> Option<Snapshot> {
        let rows = self
            .call("core.get_torrents_status", request(&stream.hash))
            .await
            .ok()?;
        snapshot(rows, stream)
    }

    pub(crate) async fn stream_identity(&self, stream: &Stream) -> Option<Identity> {
        let daemon = daemon(self.call("web.get_hosts", json!([])).await.ok()?)?;
        let added = self.snapshot(stream).await?.time_added;
        // A closed cleanup ticket holds a slot while it waits. If the
        // destination already overlaps another torrent, decline up front.
        // Removal still checks again on its own authenticated session.
        let paths = self
            .call("core.get_torrents_status", json!([{}, ["save_path"]]))
            .await
            .ok()?;
        isolated(&paths, stream).then_some(Identity { daemon, added })
    }

    pub(crate) async fn seeded_files(
        &self,
        stream: &Stream,
        original: &Identity,
        wait: Clearing,
    ) -> Option<Vec<WatchFile>> {
        let s = self.snapshot(stream).await?;
        s.ready(original, wait).then_some(s.watch.files)
    }

    /// Recheck and remove on the same authenticated session. Consume the claim
    /// before sending. No reconnect or replay if the reply gets lost.
    pub(crate) async fn remove_stream(
        &self,
        stream: &Stream,
        original: &Identity,
        wait: Clearing,
        claim: impl Future<Output = bool>,
    ) -> Option<()> {
        let session = self.session.lock().await;
        let cookie = session.as_deref()?;
        let (hosts, _) = self
            .raw(Some(cookie), "web.get_hosts", json!([]))
            .await
            .ok()?;
        if daemon(hosts)? != original.daemon {
            return None;
        }
        let (paths, _) = self
            .raw(
                Some(cookie),
                "core.get_torrents_status",
                json!([{}, ["save_path"]]),
            )
            .await
            .ok()?;
        if !isolated(&paths, stream) {
            return None;
        }
        let (rows, _) = self
            .raw(
                Some(cookie),
                "core.get_torrents_status",
                request(&stream.hash),
            )
            .await
            .ok()?;
        if !snapshot(rows, stream)?.ready(original, wait) || !claim.await {
            return None;
        }
        let _ = self
            .raw(
                Some(cookie),
                "core.remove_torrent",
                json!([stream.hash, true]),
            )
            .await;
        Some(())
    }
}
