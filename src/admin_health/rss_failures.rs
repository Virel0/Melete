//! Indexers that failed in the latest RSS sync, or said they're at their limit.

use super::*;
use crate::search_missing::says_limit;

/// How many RSS syncs in a row an indexer says it's at its limit before that's a problem.
const LIMITED_SYNCS: usize = 3;

/// Indexers still searched that failed in the latest RSS sync. One that said it's at its limit
/// (429: it's left alone a while, then asked again) is a note, and a problem only when it said so
/// in each of the last [`LIMITED_SYNCS`]. One whose tracker has closed is a note too.
pub(super) async fn failed_in_latest_sync(
    pool: &SqlitePool,
    on: &[i64],
    found: &mut Found,
) -> anyhow::Result<()> {
    let recent: Vec<String> = sqlx::query_scalar(
        "SELECT indexers FROM rss_syncs ORDER BY synced_at DESC, id DESC LIMIT ?",
    )
    .bind(i64::try_from(LIMITED_SYNCS)?)
    .fetch_all(pool)
    .await?;
    #[derive(Deserialize)]
    struct Asked {
        indexer_id: i64,
        name: String,
        error: Option<String>,
    }
    let mut syncs = recent
        .iter()
        .map(|json| serde_json::from_str(json))
        .collect::<Result<Vec<Vec<Asked>>, _>>()?
        .into_iter();
    let asked = syncs.next().unwrap_or_default();
    let earlier: Vec<Vec<Asked>> = syncs.collect();
    let limited = |sync: &[Asked], id: i64| {
        sync.iter()
            .any(|a| a.indexer_id == id && a.error.as_deref().is_some_and(says_limit))
    };
    let closed = crate::indexers::from_closed(pool).await?;
    // Only ones still searched: one turned off or removed since needs nothing more.
    for a in asked.into_iter().filter(|a| on.contains(&a.indexer_id)) {
        let Some(error) = a.error else { continue };
        if closed.contains(&a.indexer_id) {
            found.add(
                "indexers",
                Level::Note,
                "indexer_closed",
                format!(
                    "{} has closed, so nothing will be found there again. You can remove it.",
                    a.name
                ),
                1,
                Some(a.indexer_id),
            );
            continue;
        }
        if says_limit(&error) {
            let every_time = earlier.len() + 1 == LIMITED_SYNCS
                && earlier.iter().all(|sync| limited(sync, a.indexer_id));
            let (level, message) = if every_time {
                (
                    Level::Problem,
                    format!(
                        "{} has said it's at its limit in each of the last {LIMITED_SYNCS} RSS \
                         syncs: {error}. Something else may be asking it often from the same \
                         address, such as a VPN others use too.",
                        a.name
                    ),
                )
            } else {
                let message = format!("{} is limiting requests (latest RSS sync): {error}", a.name);
                (Level::Note, message)
            };
            found.add(
                "indexers",
                level,
                "indexer_limited",
                message,
                1,
                Some(a.indexer_id),
            );
            continue;
        }
        found.add(
            "indexers",
            Level::Problem,
            "indexer_failed",
            format!("{} failed in the latest RSS sync: {error}", a.name),
            1,
            Some(a.indexer_id),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
