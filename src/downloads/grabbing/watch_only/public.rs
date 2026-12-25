//! For shifted pieces, require two accepted releases from the same public
//! search. Bind the original movie or single episode and recheck locally.
use super::*;
use crate::release::Episodes;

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
        a.release != b.release
            && a.id == b.id
            && a.searched == b.searched
            && a.movie == b.movie
            && a.series == b.series
            && a.season == b.season
            && a.episode == b.episode
            && a.current(pool, self).await
            && b.current(pool, other).await
    }
}
