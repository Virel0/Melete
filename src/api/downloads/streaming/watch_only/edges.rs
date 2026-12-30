//! Observe only a newly submitted watch ticket, never an existing download.
use super::*;
use crate::deluge::streaming::EdgeStart;

pub(super) fn follow(state: &DownloadState, login: Lease, id: String, mut plan: EdgeStart) {
    let Some(p) = state.pipeline.as_ref() else {
        return;
    };
    let pipeline = Arc::downgrade(p);
    let shelf = Arc::downgrade(&state.watch);
    let pool = state.pool.clone();
    let key = login.key(&id);
    tokio::spawn(async move {
        let worker = async {
            for step in 0..=9 {
                if step > 0 {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                let watch = shelf.upgrade()?;
                let p = pipeline.upgrade()?;
                let stream = watch.streams.get(&key).ok()?;
                login.check().await.ok()?;
                let allowed = async {
                    let managed: sqlx::Result<bool> = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM downloads WHERE infohash=?)",
                    )
                    .bind(&stream.hash)
                    .fetch_one(&pool)
                    .await;
                    matches!(managed, Ok(false))
                        && login.check().await.is_ok()
                        && watch.streams.live(&key)
                };
                tokio::time::timeout(
                    Duration::from_secs(3),
                    p.deluge.poll_edges(&mut plan, &stream, step == 9, allowed),
                )
                .await
                .ok()??;
            }
            Some(())
        };
        let _ = tokio::time::timeout(Duration::from_secs(60), worker).await;
    });
}
