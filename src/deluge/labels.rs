//! Deluge's Label plugin: Melete's label, made with where its finished torrents go, and given
//! to the torrents Melete adds.

use super::*;

/// What's asked about a torrent when looking for leftovers: the usual, its label, and when it
/// was added.
fn leftover_fields() -> Vec<&'static str> {
    let mut fields = STATUS_FIELDS.to_vec();
    fields.extend(["label", "time_added"]);
    fields
}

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

    /// The torrents carrying Melete's label, by hash. Fails when Deluge's answer holds one
    /// without the label, rather than take another's torrent for Melete's.
    pub async fn labelled(&self) -> Result<HashMap<String, Status>, Error> {
        self.leftovers(json!({ "label": LABEL }), |s| {
            s.label.as_deref() == Some(LABEL)
        })
        .await
    }

    /// Every torrent Deluge has in error, by hash, with its label. Fails when Deluge's answer
    /// holds one that isn't.
    pub async fn errored(&self) -> Result<HashMap<String, Status>, Error> {
        self.leftovers(json!({ "state": "Error" }), |s| s.state == "Error")
            .await
    }

    /// Every torrent Deluge has, by hash, with where it saves and its files: what it holds on
    /// the download server.
    pub async fn holdings(&self) -> Result<HashMap<String, Holding>, Error> {
        let result = self
            .call(
                "core.get_torrents_status",
                json!([{}, ["save_path", "name", "state", "files"]]),
            )
            .await?;
        serde_json::from_value(result).map_err(|err| Error::Malformed(err.to_string()))
    }

    async fn leftovers(
        &self,
        filter: Value,
        fits: impl Fn(&Status) -> bool,
    ) -> Result<HashMap<String, Status>, Error> {
        let result = self
            .call(
                "core.get_torrents_status",
                json!([filter, leftover_fields()]),
            )
            .await?;
        let found: HashMap<String, Status> =
            serde_json::from_value(result).map_err(|err| Error::Malformed(err.to_string()))?;
        if !found.values().all(fits) {
            return Err(Error::Malformed(
                "Deluge listed torrents its filter should have left out".into(),
            ));
        }
        Ok(found)
    }
}
