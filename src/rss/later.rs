//! Releases a sync looks at again next time: what stopped the grab wasn't the release, and may have
//! passed by then. A feed lists a release for a day or so and then never again, so one counted as
//! looked at while Deluge was down would be missed for good.

use super::*;

/// How many syncs try a release Deluge or its indexer failed for: about five hours of them, so an
/// indexer whose link never works isn't asked for it for ever.
const TRIES: usize = 20;

/// How a refusal begins when the indexer's link or Deluge failed (`Refused::Fetch`'s words, and
/// `deluge::Error`'s).
const FAILED: [&str; 3] = ["couldn't get the torrent: ", "can't reach Deluge", "Deluge"];

fn failed(why: &str) -> bool {
    FAILED.iter().any(|failed| why.starts_with(failed))
}

/// The titles of `grabbed` to look at again next sync:
/// - its series changed episode order during the sync: judged in the order it follows now;
/// - the download server was low on room: nothing was asked of anyone, so until there's room;
/// - Deluge or the indexer's link failed: up to [`TRIES`] syncs.
pub(super) async fn again<'a>(
    pool: &SqlitePool,
    sync_id: i64,
    grabbed: &'a [Grabbed],
    now: i64,
) -> anyhow::Result<Vec<&'a str>> {
    let (reordered, no_room) = (Refused::Reordered.to_string(), Refused::NoRoom.to_string());
    let mut again = Vec::new();
    for g in grabbed {
        let Some(why) = g.refused.as_deref() else {
            continue;
        };
        if why == reordered || why == no_room {
            again.push(g.title.as_str());
            continue;
        }
        if !failed(why) {
            continue;
        }
        let before: Vec<String> = sqlx::query_scalar(
            "SELECT json_extract(g.value, '$.refused') FROM rss_syncs s, json_each(s.grabbed) g
             WHERE s.id <> ? AND s.synced_at >= ?
               AND json_extract(g.value, '$.title') = ?
               AND json_extract(g.value, '$.refused') IS NOT NULL",
        )
        .bind(sync_id)
        .bind(now - KEEP_SECONDS)
        .bind(&g.title)
        .fetch_all(pool)
        .await?;
        if before.iter().filter(|why| failed(why)).count() + 1 < TRIES {
            again.push(g.title.as_str());
        }
    }
    Ok(again)
}
