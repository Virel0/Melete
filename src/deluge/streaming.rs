//! The requested torrent only. File progress and priority matter even in a finished torrent.
use super::*;

pub(super) mod cleanup;
mod edges;
pub(crate) use cleanup::Identity;
pub(crate) use edges::EdgeStart;

#[derive(Deserialize)]
pub(crate) struct WatchFile {
    pub(crate) index: usize,
    pub(crate) path: String,
    pub(crate) size: u64,
}

#[derive(Deserialize)]
pub(crate) struct WatchStatus {
    pub(crate) save_path: String,
    pub(crate) files: Vec<WatchFile>,
    state: String,
    is_finished: bool,
    file_progress: Vec<f64>,
    file_priorities: Vec<u8>,
    pieces: Option<Value>,
}

impl WatchStatus {
    /// Advice for a pending direct read. A malformed map gives no advice.
    pub(crate) fn pending(&self, count: usize, window: std::ops::Range<usize>) -> bool {
        let Some(pieces) = self.pieces.as_ref().and_then(Value::as_array) else {
            return false;
        };
        pieces.len() == count
            && pieces.iter().all(|n| matches!(n.as_u64(), Some(0..=3)))
            && pieces
                .get(window)
                .is_some_and(|w| w.iter().any(|n| n.as_u64() != Some(3)))
    }

    /// Deluge reports absent, available, downloading and complete pieces.
    /// Only paused holes can guide the order in which we try verified sources.
    pub(crate) fn gaps(&self, count: usize) -> Option<Vec<bool>> {
        let pieces = self.pieces.as_ref()?.as_array()?;
        if self.is_finished || self.state != "Paused" || pieces.len() != count {
            return None;
        }
        pieces
            .iter()
            .map(|piece| match piece.as_u64()? {
                0 | 1 => Some(true),
                2 | 3 => Some(false),
                _ => None,
            })
            .collect()
    }

    /// Only schedule an incomplete file already being downloaded.
    pub(crate) fn schedulable(&self, index: usize) -> bool {
        self.state == "Downloading" && self.active(index) && self.file_progress[index] < 1.
    }

    /// A listed file may be absent before its first piece arrives.
    pub(crate) fn awaiting_first_piece(&self, index: usize) -> bool {
        self.active(index) && self.file_progress[index] == 0.
    }

    pub(crate) fn active(&self, index: usize) -> bool {
        !self.is_finished
            && matches!(self.state.as_str(), "Downloading" | "Paused" | "Queued")
            && self.file_progress.len() == self.files.len()
            && self.file_priorities.len() == self.files.len()
            && self
                .file_progress
                .get(index)
                .is_some_and(|n| (0.0..=1.0).contains(n))
            && matches!(self.file_priorities.get(index), Some(1..))
    }

    /// Deluge reports per-file progress as a fraction, in torrent index order.
    pub(crate) fn complete(&self, index: usize) -> bool {
        self.is_finished
            && matches!(self.state.as_str(), "Seeding" | "Paused" | "Queued")
            && index < self.files.len()
            && self.file_progress.get(index) == Some(&1.0)
            && matches!(self.file_priorities.get(index), Some(1..))
    }
}

impl Client {
    /// Only the configured client with SFTP available gets the opt-in.
    pub(crate) fn configured(settings: &crate::config::Downloads) -> anyhow::Result<Self> {
        let mut client = Self::new(&settings.deluge_url, settings.deluge_password.clone())?;
        client.previews = settings.download_previews && settings.seedbox.is_some();
        client.playhead =
            client.previews && std::env::var("MELETE_DELUGE_PLAYHEAD").as_deref() == Ok("1");
        client.edge_start = client.previews
            && !client.playhead
            && std::env::var("MELETE_DELUGE_EDGE_START").as_deref() == Ok("1");
        Ok(client)
    }

    /// Never retry a deadline or reconnect the daemon for an optional plugin.
    pub(crate) async fn hint(
        &self,
        stream: &crate::downloads::Stream,
        index: usize,
        piece: u64,
        owner: &str,
    ) {
        use sha2::{Digest, Sha256};
        if !self.playhead || !self.previews || stream.manifest.private || index >= 4096 {
            return;
        }
        let Ok(session) = self.session.try_lock() else {
            return;
        };
        let Some(cookie) = session.as_deref() else {
            return;
        };
        let folder: String = Sha256::digest(stream.folder.trim_end_matches('/').as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let _ = self
            .raw(
                Some(cookie),
                "meleteplayhead.seek_v1",
                json!([stream.hash, folder, index, piece, owner]),
            )
            .await;
    }

    /// Only issue per-torrent options, without changing labels or global defaults.
    pub(crate) async fn start_stream(
        &self,
        stream: &crate::downloads::Stream,
        bytes: &[u8],
        edges: Option<&EdgeStart>,
    ) -> Result<(), Error> {
        use base64::Engine;
        let options = json!({"download_location":stream.folder, "move_completed":false,
            "move_completed_path":stream.folder, "sequential_download":edges.is_none(), "prioritize_first_last_pieces":true});
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let result = self
            .call(
                "core.add_torrent_file",
                json!(["watch.torrent", data, options]),
            )
            .await?;
        if hash(result)? != stream.hash
            || self.destination(&stream.hash).await?.as_ref() != Some(&stream.folder)
        {
            return Err(Error::Malformed("unexpected watch torrent".into()));
        }
        Ok(())
    }

    /// Never substitute another torrent if the server ignores the requested filter.
    pub(crate) async fn watch_files(
        &self,
        hash: &str,
        pieces: bool,
    ) -> Result<Option<WatchStatus>, Error> {
        if !self.previews || !is_hash(hash) {
            return Ok(None);
        }
        let mut fields = vec![
            "save_path",
            "files",
            "file_progress",
            "file_priorities",
            "state",
            "is_finished",
        ];
        if pieces {
            fields.push("pieces");
        }
        let query =
            |fields: &[&str]| self.call("core.get_torrents_status", json!([{"id":[hash]},fields]));
        let mut result = match query(&fields).await {
            Err(Error::Deluge { .. }) if pieces => {
                fields.pop();
                query(&fields).await?
            }
            other => other?,
        };
        let row = result.as_object_mut().and_then(|m| m.remove(hash));
        row.map(serde_json::from_value)
            .transpose()
            .map_err(|_| Error::Malformed("invalid file status".into()))
    }
}

/// The destination survives restarts and turning previews off. A name with
/// this shape keeps ordinary operations out. It never proves ownership.
pub(crate) fn reserved(path: &str) -> bool {
    path.split('/').any(|part| {
        part.strip_prefix("melete-watch-")
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

impl Client {
    /// Ask only about this torrent and only for its destination. A malformed or
    /// unrelated reply does not establish that a download is safe to adopt.
    pub(crate) async fn destination(&self, hash: &str) -> Result<Option<String>, Error> {
        let invalid = || Error::Malformed("cannot verify torrent destination".into());
        if !is_hash(hash) {
            return Err(invalid());
        }
        let result = self
            .call(
                "core.get_torrents_status",
                json!([{"id":[hash]},["save_path"]]),
            )
            .await?;
        let rows = result.as_object().ok_or_else(invalid)?;
        if rows.is_empty() {
            return Ok(None);
        }
        let path = rows
            .get(hash)
            .and_then(|row| row["save_path"].as_str())
            .ok_or_else(invalid)?;
        let path = path.trim_end_matches('/');
        if path.len() > 4096
            || path.contains('\\')
            || path.chars().any(char::is_control)
            || !path
                .strip_prefix('/')
                .is_some_and(|s| s.split('/').all(|part| !matches!(part, "" | "." | "..")))
        {
            return Err(invalid());
        }
        Ok(Some(path.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_known_states_from_a_paused_unfinished_torrent_can_guide_recovery() {
        let mut status: WatchStatus = serde_json::from_value(json!({
            "save_path":"/test","files":[],"file_progress":[],"file_priorities":[],
            "is_finished":false,"state":"Paused","pieces":[0,1,2,3]
        }))
        .unwrap();
        assert_eq!(status.gaps(4).unwrap(), [true, true, false, false]);
        assert!(status.gaps(3).is_none());
        assert!(status.gaps(5).is_none());
        status.is_finished = true;
        assert!(status.gaps(4).is_none());
        status.is_finished = false;
        status.state = "Downloading".into();
        assert!(status.gaps(4).is_none());
        status.state = "Paused".into();
        for pieces in [json!(null), json!([0, 0, 0, 4]), json!([0, 0, 0, "1"])] {
            status.pieces = Some(pieces);
            assert!(status.gaps(4).is_none());
        }
    }

    #[test]
    fn reserve_only_whole_directory_names() {
        let name = "melete-watch-0123456789abcdef0123456789abcdef";
        assert!(reserved(name));
        assert!(reserved(&format!("/data/{name}/sub")));
        for ordinary in [
            format!("a-{name}"),
            format!("{name}0"),
            format!("{name}.mkv"),
            name[..name.len() - 1].to_owned(),
            name.replace('9', "x"),
        ] {
            assert!(!reserved(&ordinary));
        }
    }

    #[tokio::test]
    async fn destination_requires_the_exact_hash_and_a_clean_absolute_path() {
        let (url, fake) = testing::start().await;
        let client = Client::new(&url, Secret::for_tests("pw")).unwrap();
        let hash = "a".repeat(40);
        assert!(client.destination("bad").await.is_err());
        assert!(fake.lock().unwrap().calls.is_empty());
        assert_eq!(client.destination(&hash).await.unwrap(), None);
        {
            let mut fake = fake.lock().unwrap();
            fake.ignores_filters = true;
            fake.torrents
                .insert("b".repeat(40), json!({"save_path":"/other"}));
        }
        assert!(client.destination(&hash).await.is_err());
        for bad in [
            "relative", "/", "/a/../b", "/a//b", "/a/./b", "/a\\b", "/a\nb",
        ] {
            fake.lock()
                .unwrap()
                .torrents
                .insert(hash.clone(), json!({"save_path":bad}));
            assert!(client.destination(&hash).await.is_err());
        }
        fake.lock()
            .unwrap()
            .torrents
            .insert(hash.clone(), json!({"save_path":"/chosen/"}));
        assert_eq!(
            client.destination(&hash).await.unwrap().as_deref(),
            Some("/chosen")
        );
    }
}
