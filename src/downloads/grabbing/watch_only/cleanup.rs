//! SFTP is read-only. Check the exact contents of the reserved destination,
//! never list the parent or follow an extra entry.
use super::*;
use std::collections::{BTreeMap, HashSet};

impl Stream {
    pub(crate) async fn enable_cleanup(&mut self, p: &Pipeline) {
        self.identity = p.deluge.stream_identity(self).await;
    }

    pub(crate) fn cleanup_enabled(&self) -> bool {
        self.identity.is_some()
    }

    // Follow the current per-indexer wait. A vanished indexer cannot silently
    // shorten a wait. Require private minima for orphaned or private metadata.
    async fn goal(&self, pool: &SqlitePool) -> Option<Clearing> {
        if let Some(id) = self.indexer {
            let (kind, ratio, hours): (Option<String>, Option<f64>, Option<f64>) =
                sqlx::query_as("SELECT tracker, seed_ratio, seed_hours FROM indexers WHERE id=?")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .ok()?;
            if let Some(kind) = kind {
                if (self.manifest.private && kind == "public")
                    || [ratio, hours]
                        .into_iter()
                        .flatten()
                        .any(|n| !n.is_finite() || n < 0.0)
                {
                    return None;
                }
                return indexer_wait(&kind, ratio, hours, true);
            }
        }
        let wait = Clearing::wait(pool).await.ok()??;
        if self.manifest.private || self.indexer.is_none() || unknown_as_private(pool).await.ok()? {
            Some(wait.as_private())
        } else {
            Some(wait)
        }
    }

    async fn exact_files(
        &self,
        seed: &crate::seedbox::Seedbox,
        files: &[deluge::streaming::WatchFile],
    ) -> Option<()> {
        let parent = seed.approved_folder();
        let name = self.folder.strip_prefix(parent)?.strip_prefix('/')?;
        let root = seed.sftp_path(parent)?;
        let dir = format!("{root}/{name}");
        if !mapped(parent)
            || !mapped(&root)
            || name.contains('/')
            || !deluge::streaming::reserved(name)
            || seed.sftp_path(&self.folder)? != dir
        {
            return None;
        }
        let conn = seed.connect_stream().await.ok()?;
        if !conn.own_folder(&root).await.ok()? {
            return None;
        }
        let mut expected = BTreeMap::<String, HashSet<&str>>::new();
        for file in files {
            let mut folder = dir.clone();
            for part in file.path.split('/') {
                if folder.len() + part.len() + 1 > 4096 || expected.len() > 256 {
                    return None;
                }
                expected.entry(folder.clone()).or_default().insert(part);
                folder.push('/');
                folder.push_str(part);
            }
        }
        // Parents sort before children. Validate all directories before files.
        for (folder, mut entries) in expected {
            if !conn.own_folder(&folder).await.ok()? {
                return None;
            }
            for item in conn.sftp.read_dir(&folder).await.ok()? {
                if !entries.remove(item.file_name().as_str()) {
                    return None;
                }
            }
            if !entries.is_empty() {
                return None;
            }
        }
        for file in files {
            let path = format!("{dir}/{}", file.path);
            let meta = conn.sftp.symlink_metadata(path).await.ok()?;
            if !meta.file_type().is_file() || meta.size != Some(file.size) {
                return None;
            }
        }
        Some(())
    }

    pub(crate) async fn cleanup(
        &self,
        pool: &SqlitePool,
        p: &Pipeline,
        claim: impl Future<Output = bool>,
    ) -> Option<()> {
        let identity = self.identity.as_ref()?;
        let wait = self.goal(pool).await?;
        let files = p.deluge.seeded_files(self, identity, wait).await?;
        self.exact_files(p.seedbox.as_ref()?, &files).await?;
        p.deluge
            .remove_stream(self, identity, wait, async {
                let managed: sqlx::Result<bool> = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM downloads WHERE infohash=? COLLATE NOCASE)",
                )
                .bind(&self.hash)
                .fetch_one(pool)
                .await;
                matches!(managed, Ok(false)) && self.goal(pool).await == Some(wait) && claim.await
            })
            .await
    }
}
