//! Only a second live watch ticket from this exact login can supply a piece.
//! Hold both leases across SFTP so cleanup cannot remove either source.
use super::*;
use crate::media_source::verified::{ALTERNATE, Missing, Recovered, Recovery};
use crate::seedbox::Connection;
use futures_util::future::BoxFuture;
use std::sync::Weak;
use std::sync::atomic::{AtomicBool, Ordering};

// A selector may remember one opaque ticket across seeks. Never hold a
// lease, file handle, torrent or piece map while the player is idle.
#[derive(Clone, Default)]
pub(in crate::api::downloads::streaming) struct Backup(
    Arc<std::sync::Mutex<Option<(Instant, String)>>>,
);

impl Backup {
    fn take(&self) -> Option<String> {
        let (at, id) = self.0.lock().expect("preview backup").take()?;
        (at.elapsed() < Duration::from_secs(30)).then_some(id)
    }

    /// Remembers a copy that gave its last pieces in `took`. One too slow for the time it would
    /// have is left for repairs, or each missing piece would wait for it in vain first.
    fn prefer(&self, key: String, took: Duration) {
        if took >= ALTERNATE {
            return;
        }
        *self.0.lock().expect("preview backup") = Some((Instant::now(), key));
    }
}

struct Support {
    retried: AtomicBool,
    shelf: Weak<Shelf>,
    pipeline: Weak<Pipeline>,
    pool: SqlitePool,
    login: Lease,
    target: Selection,
    connection: Arc<Connection>,
    schedulable: bool,
}

pub(in crate::api::downloads::streaming) fn support(
    state: &DownloadState,
    login: &Lease,
    target: Selection,
    connection: Arc<Connection>,
    schedulable: bool,
) -> Option<Box<dyn Recovery>> {
    if !matches!(target.origin, Origin::Stream(_)) {
        return None;
    }
    Some(Box::new(Support {
        retried: AtomicBool::new(false),
        shelf: Arc::downgrade(&state.watch),
        pipeline: Arc::downgrade(state.pipeline.as_ref()?),
        pool: state.pool.clone(),
        login: login.unbound(),
        target,
        connection,
        schedulable,
    }))
}

impl Recovery for Support {
    fn blocked(&self, pieces: std::ops::Range<usize>) {
        if self.schedulable {
            self.target.gap.record(pieces);
        }
    }

    fn report(&self, recovered: bool) {
        // Drop the observation when nobody is listening.
        let _ = self.target.health.send(recovered);
    }

    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async move {
            let found = self.find(&pieces).await;
            if found.is_none()
                && self.schedulable
                && let [piece] = pieces.as_slice()
            {
                let _ = tokio::time::timeout(Duration::from_secs(1), self.hint(piece)).await;
            }
            found
        })
    }

    fn alternate<'a>(&'a self, pieces: &'a [Missing]) -> Option<BoxFuture<'a, Option<Recovered>>> {
        // Consume the preference first. A timeout, cancellation or failed
        // check restores primary-first reads without another timer.
        let key = self.target.backup.take()?;
        Some(Box::pin(
            async move { self.route(pieces, Some(&key)).await },
        ))
    }

    fn recheck(&self) -> BoxFuture<'_, Option<()>> {
        Box::pin(async move {
            // One extra status check per direct response, even when a later
            // block hits another gap. Dropping the body cancels the wait.
            if !self.schedulable || self.retried.swap(true, Ordering::Relaxed) {
                return None;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Origin::Stream(id) = &self.target.origin else {
                return None;
            };
            let p = self.pipeline.upgrade()?;
            let state = DownloadState {
                watch: self.shelf.upgrade()?,
                pipeline: Some(p.clone()),
                pool: self.pool.clone(),
                slskd: None,
            };
            let mut login = self.login.unbound();
            login.check().await.ok()?;
            let (hash, files) = lookup(&state, &p, &mut login, id).await.ok()?;
            if hash != self.target.hash
                || !files.iter().any(|f| {
                    f.schedulable
                        && f.index == self.target.index
                        && f.fingerprint == self.target.fingerprint
                })
            {
                return None;
            }
            login.check().await.ok()
        })
    }
}

impl Support {
    async fn hint(&self, missing: &Missing) -> Option<()> {
        let p = self.pipeline.upgrade()?;
        if !p.deluge.playhead {
            return None;
        }
        let shelf = self.shelf.upgrade()?;
        let Origin::Stream(id) = &self.target.origin else {
            return None;
        };
        let key = self.login.key(id);
        let target = shelf.streams.get(&key).ok()?;
        let index = self.target.index;
        let piece = missing.deadline_piece(&target.manifest, index)?;
        // A random owner belongs to the ticket, never the browser selector.
        // Rate limit retries and concurrent requests even if the plugin is absent.
        let owner = {
            let mut tickets = shelf.streams.tickets.lock().expect("stream tickets");
            let t = tickets.get_mut(&key)?;
            if !Arc::ptr_eq(&t.stream, &target) || t.closed {
                return None;
            }
            let owner = match &t.hint {
                Some((_, at)) if at.elapsed() < Duration::from_secs(2) => return None,
                Some((owner, _)) => owner.clone(),
                None => {
                    let mut random = [0; 16];
                    getrandom::fill(&mut random).ok()?;
                    format!("{:032x}", u128::from_be_bytes(random))
                }
            };
            t.hint = Some((owner.clone(), Instant::now()));
            owner
        };
        // A long read can outlive the original checks. Recheck ownership,
        // folder and file before asking the daemon for a bounded window.
        let state = DownloadState {
            watch: shelf,
            pipeline: Some(p.clone()),
            pool: self.pool.clone(),
            slskd: None,
        };
        let mut login = self.login.unbound();
        login.check().await.ok()?;
        let current = view(&state, &p, &mut login, id, Inspect::Files)
            .await
            .ok()?;
        if current.hash != self.target.hash
            || !current.files.iter().any(|f| {
                f.schedulable && f.index == index && f.fingerprint == self.target.fingerprint
            })
        {
            return None;
        }
        login.check().await.ok()?;
        p.deluge.hint(&target, index, piece, &owner).await;
        Some(())
    }

    async fn find(&self, pieces: &[Missing]) -> Option<Recovered> {
        self.route(pieces, None).await
    }

    async fn route(&self, pieces: &[Missing], preferred: Option<&str>) -> Option<Recovered> {
        let began = Instant::now();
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
            .filter(|((owner, key), t)| {
                preferred.is_none_or(|want| want == key.as_str())
                    && self.login.owns(owner)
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
        let View {
            hash, files, gaps, ..
        } = view(&state, &p, &mut primary, id, Inspect::Recovery)
            .await
            .ok()?;
        let video = files
            .iter()
            .find(|v| v.index == self.target.index && v.fingerprint == self.target.fingerprint)?;
        if hash != self.target.hash || (preferred.is_some() && video.complete) {
            return None;
        }
        for (shifted, _, id, other) in candidates {
            let switching = preferred.is_some();
            if (shifted || switching) && !target.same_public_search(&other, &self.pool).await {
                continue;
            }
            primary.check().await.ok()?;
            if let Some((bytes, complete)) = self.try_ticket(&state, &p, &id, pieces, shifted).await
            {
                // A single matching piece is sufficient for repair only.
                // Promotion needs the entire file and the same public search.
                let exact =
                    !video.complete && complete && target.manifest.same_video(&other.manifest);
                let linked =
                    (shifted || exact) && target.same_public_search(&other, &self.pool).await;
                if ((shifted || switching) && !linked) || (switching && !exact) {
                    continue;
                }
                primary.check().await.ok()?;
                if state.watch.streams.get(&self.login.key(&id)).is_ok() {
                    if exact && linked {
                        self.target.backup.prefer(id, began.elapsed());
                    }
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
    ) -> Option<(Vec<u8>, bool)> {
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
                return Some((bytes, video.complete));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_too_slow_to_go_first_is_kept_for_repairs() {
        let backup = Backup::default();
        backup.prefer("slow".into(), ALTERNATE);
        assert!(backup.take().is_none());
        backup.prefer("quick".into(), ALTERNATE / 2);
        assert_eq!(backup.take().as_deref(), Some("quick"));
        assert!(backup.take().is_none());
    }
}
