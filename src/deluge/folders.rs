//! Folder discovery uses a temporary Web session without reconnecting Deluge,
//! reading its entire configuration or asking for any torrent information.
use super::*;

#[derive(Deserialize)]
pub(crate) struct Locations {
    pub(crate) download_location: String,
    pub(crate) move_completed: bool,
    pub(crate) move_completed_path: Option<String>,
}

impl Client {
    pub(crate) async fn folder_settings(&self) -> Result<Locations, Error> {
        let (accepted, cookie) = self
            .raw(None, "auth.login", json!([self.password.expose()]))
            .await?;
        let cookie = cookie.filter(|_| accepted == true).ok_or(Error::Rejected)?;
        // The normal call helper can change the daemon connection. Discovery
        // must leave a disconnected daemon alone and close its own session.
        let result = self.read_folders(&cookie).await;
        let _ = self
            .raw(Some(&cookie), "auth.delete_session", json!([]))
            .await;
        result
    }

    async fn read_folders(&self, cookie: &str) -> Result<Locations, Error> {
        if self.raw(Some(cookie), "web.connected", json!([])).await?.0 != true {
            return Err(Error::NoDaemon);
        }
        let fields = ["download_location", "move_completed", "move_completed_path"];
        let (folders, _) = self
            .raw(Some(cookie), "core.get_config_values", json!([fields]))
            .await?;
        serde_json::from_value(folders)
            .map_err(|_| Error::Malformed("invalid download folder settings".into()))
    }
}
