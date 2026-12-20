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

/// For an anime show with its own audio choice, within each quality rank, dual-audio releases
/// first, in the order they came otherwise: they keep the original language beside the one
/// chosen. Any other title's releases keep their order.
pub(in crate::rss) fn dual_audio_first(releases: &mut [(i64, String, String)], wanted: &Wanted) {
    if !wanted.dual_first {
        return;
    }
    releases.sort_by_key(|(_, title, decision)| {
        let rank = serde_json::from_str::<serde_json::Value>(decision)
            .ok()
            .and_then(|d| d["rank"].as_i64());
        (std::cmp::Reverse(rank), !release::parse(title).dual_audio)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn wanted(pool: &SqlitePool, id: i64) -> Wanted {
        let target = Target::Series {
            id,
            season: 1,
            episode: None,
        };
        search::load_wanted(pool, target).await.unwrap().unwrap()
    }

    #[tokio::test]
    async fn an_anime_show_with_its_own_audio_tries_dual_audio_releases_first() {
        let pool = crate::db::open_in_memory().await;
        sqlx::query(
            "INSERT INTO wanted_series (id, tvdb_id, title, monitored, series_type, source,
                 added_at, original_language)
             VALUES (1, 1, 'Show', 1, 'anime', 'manual', 0, 'ja'),
                    (2, 2, 'Other', 1, 'standard', 'manual', 0, 'ja')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let releases = || {
            let release = |id: i64, title: &str, rank: i64| {
                (id, title.to_owned(), format!("{{\"rank\":{rank}}}"))
            };
            vec![
                release(1, "Show.S01E01.1080p.WEB-DL.H264-A", 5),
                release(2, "Show.S01E01.1080p.WEB-DL.Dual.Audio.H264-B", 5),
                release(3, "Show.S01E01.2160p.WEB-DL.H265-C", 7),
            ]
        };
        let order = |releases: &[(i64, String, String)]| -> Vec<i64> {
            releases.iter().map(|r| r.0).collect()
        };
        // Without a choice of its own, the order stays.
        let mut tried = releases();
        dual_audio_first(&mut tried, &wanted(&pool, 1).await);
        assert_eq!(order(&tried), [1, 2, 3]);
        sqlx::query("UPDATE wanted_series SET audio_language = 'en'")
            .execute(&pool)
            .await
            .unwrap();
        // With one, dual audio first within a quality rank; the better quality still first.
        let mut tried = releases();
        dual_audio_first(&mut tried, &wanted(&pool, 1).await);
        assert_eq!(order(&tried), [3, 2, 1]);
        // RSS loads it so too.
        let synced = search::monitored_wanted(&pool).await.unwrap();
        let flags: Vec<bool> = synced.iter().map(|(_, w)| w.dual_first).collect();
        assert_eq!(flags, [true, false]);
        // Not anime: the order stays.
        let mut tried = releases();
        dual_audio_first(&mut tried, &wanted(&pool, 2).await);
        assert_eq!(order(&tried), [1, 2, 3]);
    }
}
