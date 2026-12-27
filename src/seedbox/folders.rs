//! Test directory names from a connected Deluge daemon against pinned SFTP.
//! No listings, file reads, writes, external lookups or agent commands.
use super::*;
use crate::deluge::folders::{Check, Isolation, Locations};
use std::collections::BTreeSet;

#[derive(Serialize)]
pub(crate) struct Suggestions {
    completed: Option<String>,
    active: Option<String>,
    separate: bool,
    ambiguous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cleanup: Option<Check>,
}

impl Suggestions {
    pub(crate) fn set_check(&mut self, check: Option<Check>) {
        self.cleanup = check.map(|mut result| {
            if self.completed.is_none() {
                result.completed = Isolation::Unknown;
            }
            if self.active.is_none() {
                result.active = Isolation::Unknown;
            }
            result
        });
    }
}

// Never offer an account root, a hidden directory, a mapping separator or an
// unbounded path. Keep even two maximum paths inside the settings field limit.
fn folder(path: &str) -> Option<&str> {
    let path = path.trim_end_matches('/');
    let parts = path.strip_prefix('/')?;
    (path.len() <= 960
        && parts.split('/').count() <= 12
        && parts.split('/').all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && p.trim() == p
                && p.chars()
                    .all(|c| c.is_alphanumeric() || " .-_()[]".contains(c))
        }))
    .then_some(path)
}

fn downloads(part: &str) -> bool {
    matches!(
        part.to_ascii_lowercase().as_str(),
        "download"
            | "downloads"
            | "torrents"
            | "complete"
            | "completed"
            | "incomplete"
            | "finished"
            | "downloading"
            | "melete"
    )
}

// A provider may expose just the downloads tree over SFTP. Only shorten at
// recognizable folder names. Do not walk arbitrary directory trees looking for
// names or try to infer a mapping to "/" from a missing directory.
fn candidates(deluge: &str, home: &str, custom: bool) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for (at, _) in deluge.match_indices('/') {
        let suffix = &deluge[at..];
        let named = downloads(suffix[1..].split('/').next().unwrap_or_default());
        if !named && at != 0 {
            continue;
        }
        let mut propose = |path: String| {
            let below_home = home != "/" && path.starts_with(&format!("{home}/"));
            if path != home
                && !home.starts_with(&format!("{path}/"))
                && folder(&path).is_some()
                && (custom && below_home || path.split('/').any(downloads))
            {
                paths.insert(path);
            }
        };
        propose(suffix.to_owned());
        if home != "/" && named {
            propose(format!("{home}{suffix}"));
        }
        if paths.len() >= 6 {
            break;
        }
    }
    paths
}

async fn directory(sftp: &SftpSession, path: &str) -> bool {
    // realpath alone can silently resolve a link. Require each parent and
    // the final component to be directories without following links.
    for end in path
        .match_indices('/')
        .skip(1)
        .map(|(i, _)| i)
        .chain([path.len()])
    {
        if !sftp
            .symlink_metadata(&path[..end])
            .await
            .is_ok_and(|m| m.is_dir())
        {
            return false;
        }
    }
    sftp.canonicalize(path)
        .await
        .is_ok_and(|actual| actual == path)
}

async fn find(
    sftp: &SftpSession,
    deluge: &str,
    home: &str,
    custom: bool,
) -> (Option<String>, bool) {
    let mut found = None;
    for path in candidates(deluge, home, custom) {
        if directory(sftp, &path).await {
            if found.is_some() {
                return (None, true);
            }
            found = Some(path);
        }
    }
    (found, false)
}

impl Seedbox {
    pub(crate) async fn suggest_folders(
        &self,
        settings: Locations,
        own: Option<&str>,
    ) -> Result<Suggestions, ()> {
        // A daemon may see the root of a restricted volume as its active
        // folder. Skip that mapping while still checking its completed folder.
        let (active, completed) = settings.targets(own);
        let active = match (own, active) {
            (None, "/") => "/",
            _ => folder(active).ok_or(())?,
        };
        let completed = if settings.move_completed && own.is_none() {
            folder(completed).ok_or(())?
        } else {
            active
        };
        let conn = self.connect().await.map_err(|_| ())?;
        let home = conn.sftp.canonicalize(".").await.map_err(|_| ())?;
        let home = if home == "/" {
            "/"
        } else {
            folder(&home).ok_or(())?
        };
        let (done, mut ambiguous) = find(&conn.sftp, completed, home, own.is_some()).await;
        let separate = active != completed;
        let ongoing = if separate {
            let (ongoing, unclear) = find(&conn.sftp, active, home, false).await;
            ambiguous |= unclear;
            ongoing
        } else {
            done.clone()
        };
        // The same suffix under different Deluge paths doesn't prove that
        // both map to a single SFTP location. Leave the decision to the admin.
        if separate && done.is_some() && done == ongoing {
            ambiguous = true;
        }
        Ok(Suggestions {
            completed: done
                .filter(|_| !ambiguous)
                .map(|p| format!("{completed}={p}")),
            active: ongoing
                .filter(|_| !ambiguous)
                .map(|p| format!("{active}={p}")),
            separate,
            ambiguous,
            cleanup: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn server(port: u16, pin: String) -> Seedbox {
        Seedbox::new(config::Seedbox {
            host: "127.0.0.1".into(),
            port,
            user: "user".into(),
            password: config::Secret::for_tests("pw"),
            host_key: pin,
            deluge_dir: "/unused".into(),
            sftp_dir: "/unused".into(),
        })
    }
    fn folders(active: &str, completed: Option<&str>) -> Locations {
        Locations {
            download_location: active.into(),
            move_completed: completed.is_some(),
            move_completed_path: completed.map(str::to_owned),
        }
    }

    #[test]
    fn no_roots_hidden_names_traversal_or_mapping_injection() {
        for path in [
            "/",
            "relative",
            "//a",
            "/downloads/../keys",
            "/.ssh",
            "/a=b",
            "/a\\b",
            "/a\nb",
            "/a\u{202e}b",
            "/a//b",
        ] {
            assert!(folder(path).is_none());
        }
        assert!(candidates("/home/user", "/home/user", false).is_empty());
        assert!(candidates("/home/user", "/", true).is_empty());
        assert!(candidates("/Downloads", "/home/user", false).contains("/home/user/Downloads"));
        assert!(
            candidates("/home/user/private", "/home/user", true).contains("/home/user/private")
        );
        let paths = candidates("/home/b/Downloads/Completed", "/", false);
        assert!(paths.contains("/Completed"));
        assert!(!paths.contains("/"));
        assert!(!paths.contains("/home/b"));
        assert!(!paths.contains("/b/Downloads/Completed"));
    }

    #[tokio::test]
    async fn only_existing_distinct_directories_can_be_matched() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str| std::fs::create_dir_all(root.path().join(path)).unwrap();
        write("Completed");
        write("Incomplete");
        let remote = testing::start(root.path()).await;
        let server = server(remote.port, remote.fingerprint.clone());
        let get = || {
            server.suggest_folders(
                folders(
                    "/data/Downloads/Incomplete",
                    Some("/data/Downloads/Completed"),
                ),
                None,
            )
        };
        let found = get().await.unwrap();
        assert_eq!(
            found.active.as_deref(),
            Some("/data/Downloads/Incomplete=/Incomplete")
        );
        assert_eq!(
            found.completed.as_deref(),
            Some("/data/Downloads/Completed=/Completed")
        );
        assert!(found.separate && !found.ambiguous);
        let restricted = server
            .suggest_folders(folders("/", Some("/Completed")), None)
            .await
            .unwrap();
        assert!(restricted.separate && restricted.active.is_none());
        assert_eq!(
            restricted.completed.as_deref(),
            Some("/Completed=/Completed")
        );
        let same = server
            .suggest_folders(folders("/x/Completed", Some("/y/Completed")), None)
            .await
            .unwrap();
        assert!(same.ambiguous && same.active.is_none() && same.completed.is_none());
        write("Downloads/Completed");
        let ambiguous = get().await.unwrap();
        assert!(ambiguous.ambiguous && ambiguous.completed.is_none());
        write("Completed/melete");
        let own = server
            .suggest_folders(folders("/unrelated", None), Some("/user/Completed/melete"))
            .await
            .unwrap();
        assert_eq!(
            own.completed.as_deref(),
            Some("/user/Completed/melete=/Completed/melete")
        );
        assert_eq!(own.completed, own.active);
        assert!(!own.separate);
    }

    #[tokio::test]
    async fn reject_symlinks_and_a_changed_host_key() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("private")).unwrap();
        std::os::unix::fs::symlink("private", root.path().join("Downloads")).unwrap();
        std::fs::create_dir(root.path().join("private/Completed")).unwrap();
        let remote = testing::start(root.path()).await;
        let locations = || folders("/Downloads/Completed", None);
        assert!(
            server(remote.port, format!("SHA256:{}", "A".repeat(43)))
                .suggest_folders(locations(), None)
                .await
                .is_err()
        );
        assert!(remote.passwords.lock().unwrap().is_empty());
        let report = server(remote.port, remote.fingerprint.clone())
            .suggest_folders(locations(), None)
            .await
            .unwrap();
        assert!(report.completed.is_none() && report.active.is_none());
    }
}
