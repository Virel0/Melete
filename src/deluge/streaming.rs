//! The requested torrent only. File progress and priority matter even in a finished torrent.
use super::*;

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
}

impl WatchStatus {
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
        Ok(client)
    }

    /// Never substitute another torrent if the server ignores the requested filter.
    pub(crate) async fn watch_files(&self, hash: &str) -> Result<Option<WatchStatus>, Error> {
        if !self.previews || !is_hash(hash) {
            return Ok(None);
        }
        let fields = [
            "save_path",
            "files",
            "file_progress",
            "file_priorities",
            "state",
            "is_finished",
        ];
        let mut result = self
            .call("core.get_torrents_status", json!([{"id":[hash]},fields]))
            .await?;
        let row = result.as_object_mut().and_then(|m| m.remove(hash));
        row.map(serde_json::from_value)
            .transpose()
            .map_err(|_| Error::Malformed("invalid file status".into()))
    }
}
