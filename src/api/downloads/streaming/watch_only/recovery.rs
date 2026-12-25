//! Only a second live watch ticket from this exact login can supply a piece.
//! Hold both leases across SFTP so cleanup cannot remove either source.
use super::*;
use crate::media_source::verified::{Missing, Recovery};
use crate::seedbox::Connection;
use futures_util::future::BoxFuture;
use std::sync::Weak;

struct Support {
    shelf: Weak<Shelf>,
    pipeline: Weak<Pipeline>,
    pool: SqlitePool,
    login: Lease,
    target: Selection,
    connection: Arc<Connection>,
}

pub(in crate::api::downloads::streaming) fn support(
    state: &DownloadState,
    login: &Lease,
    target: Selection,
    connection: Arc<Connection>,
) -> Option<Box<dyn Recovery>> {
    if !matches!(target.origin, Origin::Stream(_)) {
        return None;
    }
    Some(Box::new(Support {
        shelf: Arc::downgrade(&state.watch),
        pipeline: Arc::downgrade(state.pipeline.as_ref()?),
        pool: state.pool.clone(),
        login: login.unbound(),
        target,
        connection,
    }))
}

impl Recovery for Support {
    fn read(&self, piece: Missing) -> BoxFuture<'_, Option<Vec<u8>>> {
        Box::pin(self.find(piece))
    }
}

impl Support {
    async fn find(&self, piece: Missing) -> Option<Vec<u8>> {
        let shelf = self.shelf.upgrade()?;
        let p = self.pipeline.upgrade()?;
        let Origin::Stream(id) = &self.target.origin else {
            return None;
        };
        // Check recent manifests locally before touching another ticket's
        // idle timer or asking the download server for its status.
        let mut candidates: Vec<_> = shelf
            .streams
            .tickets
            .lock()
            .expect("stream tickets")
            .iter()
            .filter(|((owner, _), t)| {
                self.login.owns(owner)
                    && !t.closed
                    && t.until > Instant::now()
                    && t.stream.hash != self.target.hash
                    && !t.stream.manifest.private
            })
            .map(|((_, id), t)| (t.until, id.clone(), t.stream.manifest.clone()))
            .collect();
        candidates.retain(|(_, _, m)| (0..m.count()).any(|i| piece.matches(m, i)));
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|(until, ..)| std::cmp::Reverse(*until));
        let state = DownloadState {
            watch: shelf,
            pipeline: Some(p.clone()),
            pool: self.pool.clone(),
            slskd: None,
        };
        let mut primary = self.login.unbound();
        primary.check().await.ok()?;
        let (hash, files) = lookup(&state, &p, &mut primary, id).await.ok()?;
        if hash != self.target.hash
            || !files
                .iter()
                .any(|v| v.index == self.target.index && v.fingerprint == self.target.fingerprint)
        {
            return None;
        }
        for (_, id, _) in candidates {
            primary.check().await.ok()?;
            if let Some(bytes) = self.try_ticket(&state, &p, &id, piece).await {
                primary.check().await.ok()?;
                return Some(bytes);
            }
        }
        None
    }

    async fn try_ticket(
        &self,
        state: &DownloadState,
        p: &Pipeline,
        id: &str,
        piece: Missing,
    ) -> Option<Vec<u8>> {
        let mut donor = self.login.unbound();
        let (hash, files) = lookup(state, p, &mut donor, id).await.ok()?;
        if hash == self.target.hash {
            return None;
        }
        for video in files
            .into_iter()
            .filter(|v| {
                v.mapping
                    .as_ref()
                    .is_some_and(|m| piece.matches(&m.manifest, v.index))
            })
            .take(2)
        {
            donor.check().await.ok()?;
            // Share the pinned transport with this response only. Recheck
            // each destination and open a fresh handle for every piece.
            let connection = self.connection.clone();
            let mapping = video.mapping?;
            if !connection.own_folder(&mapping.root).await.ok()? {
                return None;
            }
            let Ok(source) = crate::media_source::remote(
                connection,
                &video.mapped,
                video.folder,
                video.size,
                Some((mapping, video.index)),
                None,
            )
            .await
            else {
                continue;
            };
            donor.check().await.ok()?;
            if let Some(bytes) = piece.read(&source).await {
                donor.check().await.ok()?;
                return Some(bytes);
            }
        }
        None
    }
}
