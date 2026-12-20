//! The order a search's accepted releases are tried in.

use super::*;

/// A search's accepted results not blocklisted, best first: by quality rank, then custom format
/// score, then seeders.
pub(in crate::rss) async fn accepted(
    pool: &SqlitePool,
    search_id: i64,
) -> sqlx::Result<Vec<(i64, String, String)>> {
    sqlx::query_as(
        "SELECT id, title, decision FROM release_decisions WHERE search_id = ? AND accepted = 1
           AND lower(title) NOT IN (SELECT lower(title) FROM blocklist)
         ORDER BY json_extract(decision, '$.rank') DESC NULLS LAST,
                  json_extract(decision, '$.score') DESC, seeders DESC NULLS LAST, id",
    )
    .bind(search_id)
    .fetch_all(pool)
    .await
}

/// Within each quality rank, releases holding fewer seasons first, in the order they came
/// otherwise: a season's own pack before a pack of several, so a season isn't fetched as part of
/// a far larger download when a pack of it alone is as good.
pub(in crate::rss) fn fewer_seasons_first(releases: &mut [(i64, String, String)]) {
    let key = |(_, title, decision): &(i64, String, String)| {
        let rank = serde_json::from_str::<serde_json::Value>(decision)
            .ok()
            .and_then(|d| d["rank"].as_i64());
        let seasons = match release::parse(title).episodes {
            Episodes::Seasons(seasons) => seasons.len(),
            Episodes::CompleteSeries => usize::MAX,
            _ => 1,
        };
        (std::cmp::Reverse(rank), seasons)
    };
    releases.sort_by_key(key);
}
