//! Only a second live watch ticket from this exact login can supply a piece.
//! Hold both leases across SFTP so cleanup cannot remove either source.
use super::*;
use crate::media_source::verified::{Missing, Recovered, Recovery};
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
    fn report(&self, recovered: bool) {
        // Drop the observation when nobody is listening.
        let _ = self.target.health.send(recovered);
    }

    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async move { self.find(&pieces).await })
    }
}

impl Support {
    async fn find(&self, pieces: &[Missing]) -> Option<Recovered> {
        let shelf = self.shelf.upgrade()?;
        let p = self.pipeline.upgrade()?;
        let Origin::Stream(id) = &self.target.origin else {
            return None;
        };
        // Check recent manifests locally before touching another ticket's
        // idle timer or asking the download server for its status.
        let tickets: Vec<_> = shelf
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
            .map(|((_, id), t)| (t.until, id.clone(), t.stream.clone()))
            .collect();
        let mut candidates = vec![];
        for (until, key, stream) in tickets {
            let m = &stream.manifest;
            let aligned = (0..m.count()).any(|i| pieces.iter().all(|piece| piece.matches(m, i)));
            if aligned || (0..m.count()).any(|i| pieces.iter().all(|piece| piece.shifted(m, i))) {
                candidates.push((!aligned, std::cmp::Reverse(until), key, stream));
            }
        }
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|(shifted, until, ..)| (*shifted, *until));
        let target = shelf.streams.get(&self.login.key(id)).ok()?;
        let state = DownloadState {
            watch: shelf,
            pipeline: Some(p.clone()),
            pool: self.pool.clone(),
            slskd: None,
        };
        let mut primary = self.login.unbound();
        primary.check().await.ok()?;
        let View { hash, files, gaps } = view(&state, &p, &mut primary, id, true).await.ok()?;
        if hash != self.target.hash
            || !files
                .iter()
                .any(|v| v.index == self.target.index && v.fingerprint == self.target.fingerprint)
        {
            return None;
        }
        for (shifted, _, id, other) in candidates {
            if shifted && !target.same_public_search(&other, &self.pool).await {
                continue;
            }
            primary.check().await.ok()?;
            if let Some(bytes) = self.try_ticket(&state, &p, &id, pieces, shifted).await {
                if shifted && !target.same_public_search(&other, &self.pool).await {
                    continue;
                }
                primary.check().await.ok()?;
                if state.watch.streams.get(&self.login.key(&id)).is_ok() {
                    return Some(Recovered { bytes, gaps });
                }
            }
        }
        None
    }

    async fn try_ticket(
        &self,
        state: &DownloadState,
        p: &Pipeline,
        id: &str,
        pieces: &[Missing],
        shifted: bool,
    ) -> Option<Vec<u8>> {
        let mut donor = self.login.unbound();
        let (hash, files) = lookup(state, p, &mut donor, id).await.ok()?;
        if hash == self.target.hash {
            return None;
        }
        for video in files
            .into_iter()
            .filter(|v| {
                v.mapping.as_ref().is_some_and(|m| {
                    if shifted {
                        pieces
                            .iter()
                            .all(|piece| piece.shifted(&m.manifest, v.index))
                    } else {
                        pieces
                            .iter()
                            .all(|piece| piece.matches(&m.manifest, v.index))
                    }
                })
            })
            .take(2)
        {
            donor.check().await.ok()?;
            // Share the pinned transport with this response only. Recheck
            // each destination and open a fresh handle for each batch.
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
            if let Some(bytes) = Missing::read_all(pieces, &source).await {
                donor.check().await.ok()?;
                return Some(bytes);
            }
        }
        None
    }
}
