//! For shifted pieces, require two accepted releases from the same public
//! search. Bind the original movie or single episode and recheck locally.
use super::*;
use crate::release::Episodes;
use std::collections::HashSet;

#[derive(PartialEq)]
pub(super) struct Search {
    release: i64,
    id: i64,
    searched: i64,
    movie: Option<i64>,
    series: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
}

impl Search {
    pub(super) async fn capture(
        pool: &SqlitePool,
        release: i64,
        row: &ReleaseRow,
        hash: &str,
    ) -> Option<Self> {
        match crate::release::parse(&row.title).episodes {
            Episodes::None if row.wanted_movie_id.is_some() => {}
            Episodes::Standard { season, episodes }
                if row.wanted_series_id.is_some()
                    && row.season == Some(season)
                    && episodes.len() == 1
                    && row.episode == Some(episodes[0]) => {}
            _ => return None,
        }
        let (id, searched) = sqlx::query_as(
            "SELECT s.id, s.searched_at FROM release_decisions d
             JOIN searches s ON s.id=d.search_id JOIN indexers i ON i.id=d.indexer_id
             WHERE d.id=? AND d.title=? AND d.download_url=? AND d.accepted AND d.soulseek IS NULL
               AND i.id=? AND i.enabled AND NOT i.turned_off AND i.tracker='public'
               AND (d.infohash IS NULL OR lower(d.infohash)=?)",
        )
        .bind(release)
        .bind(&row.title)
        .bind(row.download_url.as_ref()?)
        .bind(row.indexer_id?)
        .bind(hash)
        .fetch_optional(pool)
        .await
        .ok()??;
        Some(Self {
            release,
            id,
            searched,
            movie: row.wanted_movie_id,
            series: row.wanted_series_id,
            season: row.season,
            episode: row.episode,
        })
    }

    fn same_target(&self, other: &Self) -> bool {
        self.release != other.release
            && self.id == other.id
            && self.searched == other.searched
            && self.movie == other.movie
            && self.series == other.series
            && self.season == other.season
            && self.episode == other.episode
    }

    async fn current(&self, pool: &SqlitePool, stream: &Stream) -> bool {
        let Ok(Ok(row)) = grabbable(pool, self.release, false).await else {
            return false;
        };
        row.indexer_id == stream.indexer
            && row.title == stream.title
            && Self::capture(pool, self.release, &row, &stream.hash)
                .await
                .as_ref()
                == Some(self)
    }
}

impl Stream {
    pub(crate) async fn same_public_search(&self, other: &Self, pool: &SqlitePool) -> bool {
        let (Some(a), Some(b)) = (&self.search, &other.search) else {
            return false;
        };
        a.same_target(b) && a.current(pool, self).await && b.current(pool, other).await
    }
}

// A size match is a hint for the search result view. It never authorizes
// a download or substitutes for verifying the pieces of two live tickets.
impl Stream {
    pub(crate) async fn candidates(
        &self,
        pool: &SqlitePool,
        search: i64,
        open: &mut HashSet<String>,
    ) -> anyhow::Result<Vec<i64>> {
        let Some(source) = self.search.as_ref().filter(|s| s.id == search) else {
            return Ok(Vec::new());
        };
        if !source.current(pool, self).await
            || crate::blocklist::blocks(pool, &self.title, Some(&self.hash)).await?
            || existing(pool, &self.hash).await?.is_some()
        {
            return Ok(Vec::new());
        }
        let (largest, total) = self.manifest.release_sizes();
        let total = i64::try_from(total)?;
        // Allow a few companion files. Prefer the closest size, then the
        // highest reported seeder count. Bound follow-up policy checks.
        let margin = (total / 100).clamp(65536, 32 * 1024 * 1024);
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT d.id, lower(d.infohash) FROM release_decisions d
             JOIN indexers i ON i.id=d.indexer_id
             WHERE d.search_id=? AND d.id<>? AND d.accepted AND d.soulseek IS NULL
               AND d.download_url IS NOT NULL AND length(d.download_url)>0
               AND i.enabled AND NOT i.turned_off AND i.tracker='public'
               AND length(d.infohash)=40 AND lower(d.infohash)<>?
               AND d.size BETWEEN ? AND ?
               AND NOT EXISTS (SELECT 1 FROM downloads WHERE infohash=lower(d.infohash))
             ORDER BY abs(d.size-?), d.seeders DESC, d.id LIMIT 8",
        )
        .bind(search)
        .bind(source.release)
        .bind(&self.hash)
        .bind(i64::try_from(largest)?.max(total - margin))
        .bind(total.saturating_add(margin))
        .bind(total)
        .fetch_all(pool)
        .await?;
        let mut choices = Vec::new();
        for (id, hash) in rows {
            if !deluge::is_hash(&hash) || open.contains(&hash) {
                continue;
            }
            let Ok(row) = grabbable(pool, id, false).await? else {
                continue;
            };
            if row.title.len() > 2048
                || row.title.chars().any(char::is_control)
                || crate::blocklist::blocks(pool, &row.title, Some(&hash)).await?
            {
                continue;
            }
            let Some(candidate) = Search::capture(pool, id, &row, &hash).await else {
                continue;
            };
            if source.same_target(&candidate) {
                choices.push(id);
                open.insert(hash);
                if choices.len() == 3 {
                    break;
                }
            }
        }
        Ok(choices)
    }
}
