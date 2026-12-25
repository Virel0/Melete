//! The requested torrent only. File progress and priority matter even in a finished torrent.
use super::*;

mod cleanup;
pub(crate) use cleanup::Identity;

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

    /// Only issue per-torrent options, without changing labels or global defaults.
    pub(crate) async fn start_stream(
        &self,
        stream: &crate::downloads::Stream,
        bytes: &[u8],
    ) -> Result<(), Error> {
        use base64::Engine;
        let options = json!({"download_location":stream.folder, "move_completed":false,
            "move_completed_path":stream.folder, "sequential_download":true, "prioritize_first_last_pieces":true});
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
