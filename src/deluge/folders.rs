//! Folder discovery uses a temporary Web session without reconnecting Deluge,
//! reading its entire configuration or requesting save paths unless asked.
use super::streaming::cleanup::{checked_path, daemon};
use super::*;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Isolation {
    Shared,
    NoOverlap,
    Unknown,
}

#[derive(serde::Serialize)]
pub(crate) struct Check {
    pub(crate) completed: Isolation,
    pub(crate) active: Isolation,
}

// A watch stream gets a new random child. An existing sibling is fine,
// but a save path at or above the proposed parent rules out cleanup.
fn assess(paths: Option<&Value>, parent: &str) -> Isolation {
    let Some(rows) = paths.and_then(Value::as_object) else {
        return Isolation::Unknown;
    };
    if !parent.starts_with('/') || parent.trim_end_matches('/').is_empty() {
        return Isolation::Unknown;
    }
    let mut result = Isolation::NoOverlap;
    for (hash, row) in rows {
        let Some(path) = row["save_path"]
            .as_str()
            .and_then(|p| checked_path(hash, p))
        else {
            result = Isolation::Unknown;
            continue;
        };
        if Path::new(parent).starts_with(path) {
            return Isolation::Shared;
        }
    }
    result
}

#[derive(Deserialize)]
pub(crate) struct Locations {
    pub(crate) download_location: String,
    pub(crate) move_completed: bool,
    pub(crate) move_completed_path: Option<String>,
}

impl Locations {
    pub(crate) fn targets<'a>(&'a self, own: Option<&'a str>) -> (&'a str, &'a str) {
        let active = own.unwrap_or(&self.download_location);
        let completed = if self.move_completed && own.is_none() {
            self.move_completed_path.as_deref().unwrap_or_default()
        } else {
            active
        };
        (active, completed)
    }
}

impl Client {
    /// The room left, in bytes, on the disk holding `folder` (Deluge's download folder when
    /// None); None when Deluge can't say (it answers -1 for a folder it can't find).
    pub async fn free_space(&self, folder: Option<&str>) -> Result<Option<i64>, Error> {
        let params = match folder {
            Some(folder) => json!([folder]),
            None => json!([]),
        };
        let result = self.call("core.get_free_space", params).await?;
        let bytes = result
            .as_i64()
            .ok_or_else(|| Error::Malformed(format!("no free space in {result}")))?;
        Ok((bytes >= 0).then_some(bytes))
    }

    pub(crate) async fn folder_settings(
        &self,
        check: bool,
        own: Option<&str>,
    ) -> Result<(Locations, Option<Check>), Error> {
        let (accepted, cookie) = self
            .raw(None, "auth.login", json!([self.password.expose()]))
            .await?;
        let cookie = cookie.filter(|_| accepted == true).ok_or(Error::Rejected)?;
        // The normal call helper can change the daemon connection. Discovery
        // must leave a disconnected daemon alone and close its own session.
        let result = self.read_folders(&cookie).await;
        let report = if let Ok(ref locations) = result
            && check
        {
            let paths =
                tokio::time::timeout(std::time::Duration::from_secs(5), self.save_paths(&cookie))
                    .await
                    .ok()
                    .flatten();
            let (active, completed) = locations.targets(own);
            Some(Check {
                completed: assess(paths.as_ref(), completed),
                active: assess(paths.as_ref(), active),
            })
        } else {
            None
        };
        let _ = self
            .raw(Some(&cookie), "auth.delete_session", json!([]))
            .await;
        result.map(|locations| (locations, report))
    }

    async fn save_paths(&self, cookie: &str) -> Option<Value> {
        let hosts = self
            .raw(Some(cookie), "web.get_hosts", json!([]))
            .await
            .ok()?
            .0;
        daemon(hosts)?;
        Some(
            self.raw(
                Some(cookie),
                "core.get_torrents_status",
                json!([{}, ["save_path"]]),
            )
            .await
            .ok()?
            .0,
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_managed_destination_replaces_both_daemon_defaults() {
        let folders = Locations {
            download_location: "/active".into(),
            move_completed: true,
            move_completed_path: Some("/done".into()),
        };
        assert_eq!(folders.targets(None), ("/active", "/done"));
        assert_eq!(folders.targets(Some("/own")), ("/own", "/own"));
    }
    #[test]
    fn check_directory_boundaries_and_fail_closed_on_incomplete_status() {
        let folder = "/downloads/Done";
        let check = |path: &str| assess(Some(&json!({"1".repeat(40):{"save_path":path}})), folder);
        assert_eq!(check("/downloads"), Isolation::Shared);
        assert_eq!(check("/downloads/Done/"), Isolation::Shared);
        assert_eq!(check("/downloads/Done/other"), Isolation::NoOverlap);
        assert_eq!(check("/downloads/Don"), Isolation::NoOverlap);
        assert_eq!(check("/downloads/../data"), Isolation::Unknown);
        assert_eq!(assess(None, folder), Isolation::Unknown);
        assert_eq!(
            assess(Some(&json!({"invalid":{}})), folder),
            Isolation::Unknown
        );
        assert_eq!(assess(Some(&json!({})), folder), Isolation::NoOverlap);
    }
}
