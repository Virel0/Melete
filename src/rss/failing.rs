//! Telling admins when an indexer keeps failing in RSS syncs, and when it answers again. It's
//! worked out from the syncs kept, so a restart neither forgets nor repeats it.

use std::collections::HashSet;

use futures_util::TryStreamExt;

use super::*;
use crate::alerts::Alert;

/// How long an indexer must have failed in every sync before admins are told: most trackers
/// that go down are back sooner.
const LONG: i64 = 3 * 3600;
/// And in how many syncs at least, so the server having been off doesn't count as failing.
const SYNCS: usize = 4;

/// The indexers that have now failed for long enough to say so, and those answering again after
/// it was said, by name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub(crate) failing: Vec<String>,
    pub(crate) back: Vec<String>,
}

/// One indexer's part in the syncs, the latest first.
struct Seen {
    id: i64,
    name: String,
    /// Whether it failed in the latest sync.
    failed: bool,
    /// How many syncs in a row it failed in before the latest, and when the last and the first of
    /// them were.
    before: Option<(usize, i64, i64)>,
}

impl Seen {
    /// Whether it had failed for long enough before the latest sync.
    fn said_before(&self) -> bool {
        self.before
            .is_some_and(|(times, last, first)| times >= SYNCS && last - first >= LONG)
    }

    /// Whether it has, counting the latest sync, at `now`.
    fn says_now(&self, now: i64) -> bool {
        self.failed
            && self
                .before
                .is_some_and(|(times, _, first)| times + 1 >= SYNCS && now - first >= LONG)
    }
}

/// What changed with the latest sync. An indexer left out of a sync (turned off, or removed)
/// starts over.
pub(super) async fn changes(pool: &SqlitePool) -> anyhow::Result<Changes> {
    let mut syncs = sqlx::query_as::<_, (i64, String)>(
        "SELECT synced_at, indexers FROM rss_syncs ORDER BY id DESC",
    )
    .fetch(pool);
    let Some((now, latest)) = syncs.try_next().await? else {
        return Ok(Changes::default());
    };
    let mut seen: Vec<Seen> = serde_json::from_str::<Vec<IndexerOutcome>>(&latest)?
        .into_iter()
        .map(|asked| Seen {
            id: asked.indexer_id,
            failed: stopped_answering(&asked),
            name: asked.name,
            before: None,
        })
        .collect();
    // Back through the syncs, for as long as what's known of any of them could still change.
    let mut open: HashSet<i64> = seen.iter().map(|s| s.id).collect();
    while !open.is_empty()
        && let Some((at, asked)) = syncs.try_next().await?
    {
        let failed: HashSet<i64> = serde_json::from_str::<Vec<IndexerOutcome>>(&asked)?
            .into_iter()
            .filter(stopped_answering)
            .map(|asked| asked.indexer_id)
            .collect();
        for one in &mut seen {
            if !open.contains(&one.id) {
                continue;
            }
            if failed.contains(&one.id) {
                let (times, last, _) = one.before.unwrap_or((0, at, at));
                one.before = Some((times + 1, last, at));
            }
            if !failed.contains(&one.id) || one.said_before() {
                open.remove(&one.id);
            }
        }
    }
    let mut changes = Changes::default();
    for one in seen {
        if one.said_before() && !one.failed {
            changes.back.push(one.name);
        } else if one.says_now(now) && !one.said_before() {
            changes.failing.push(one.name);
        }
    }
    Ok(changes)
}

/// Tells admins what the latest sync changed, as set up under Alerts. It never holds up or
/// fails the sync.
pub(super) async fn tell(pool: &SqlitePool) {
    let changes = match changes(pool).await {
        Ok(changes) => changes,
        Err(err) => {
            tracing::warn!(
                error = format!("{err:#}"),
                "couldn't tell which indexers keep failing"
            );
            return;
        }
    };
    for alert in Alert::indexers(&changes) {
        tracing::info!(
            what = alert.title,
            "an indexer stopped answering, or is back"
        );
        let pool = pool.clone();
        tokio::spawn(async move { crate::alerts::send(&pool, &alert).await });
    }
}

#[cfg(test)]
mod tests;
