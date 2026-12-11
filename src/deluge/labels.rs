//! Deluge's Label plugin: Melete's label, made with where its finished torrents go, and given
//! to the torrents Melete adds.

use super::*;

impl Client {
    /// Turns Deluge's Label plugin on unless it is, makes Melete's label unless Deluge has it,
    /// and sets where the label puts finished torrents: `folder`, or nowhere of its own (Deluge's
    /// own folders) when None. Done once for each folder; [`Client::label_set_up`] says for which.
    pub async fn set_up_label(&self, folder: Option<&str>) -> Result<(), Error> {
        let wanted = folder.map(str::to_owned);
        if self.label_ready.lock().await.as_ref() == Some(&wanted) {
            return Ok(());
        }
        let plugins = self.call("core.get_enabled_plugins", json!([])).await?;
        let plugins = plugins
            .as_array()
            .ok_or_else(|| Error::Malformed("no list of enabled plugins".into()))?;
        if !plugins.iter().any(|p| p == "Label") {
            let enabled = self.call("core.enable_plugin", json!(["Label"])).await?;
            if enabled == Value::Bool(false) {
                return Err(Error::Malformed(
                    "Deluge didn't turn its Label plugin on".into(),
                ));
            }
        }
        let labels = self.call("label.get_labels", json!([])).await?;
        let labels = labels
            .as_array()
            .ok_or_else(|| Error::Malformed("no list of labels".into()))?;
        if !labels.iter().any(|l| l == LABEL) {
            self.call("label.add", json!([LABEL])).await?;
        }
        let options = match folder {
            Some(folder) => json!({
                "apply_move_completed": true,
                "move_completed": true,
                "move_completed_path": folder,
            }),
            None => json!({ "apply_move_completed": false, "move_completed": false }),
        };
        self.call("label.set_options", json!([LABEL, options]))
            .await?;
        *self.label_ready.lock().await = Some(wanted);
        Ok(())
    }

    /// Whether Melete's label is set up, and with which folder (None for Deluge's own); None
    /// until [`Client::set_up_label`] has done it.
    pub async fn label_set_up(&self) -> Option<Option<String>> {
        self.label_ready.lock().await.clone()
    }

    /// Gives a torrent Melete's label; false when Deluge doesn't have the torrent. When Deluge
    /// no longer knows the label (removed there), it's set up again next time.
    pub async fn label(&self, hash: &str) -> Result<bool, Error> {
        match self.call("label.set_torrent", json!([hash, LABEL])).await {
            Ok(_) => Ok(true),
            Err(Error::Deluge { message, .. }) if message.contains("Unknown Torrent") => Ok(false),
            Err(err) => {
                if matches!(&err, Error::Deluge { message, .. } if message.contains("Unknown Label"))
                {
                    *self.label_ready.lock().await = None;
                }
                Err(err)
            }
        }
    }
}
