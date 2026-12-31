//! What's where a release would go: files on disk, and downloads that brought it home or will.

use super::*;
use crate::downloads::IN_THE_WAY;

/// What's where a release would go: the movie, the episodes it covers, or the whole season
/// for a pack. Files count in the wanted title's adopted folder and in any other folder known
/// by the title's ids.
pub(in crate::rss) struct Occupied {
    pub(in crate::rss) files: i64,
    /// Downloads for it that haven't failed, nor had what they brought removed since.
    pub(in crate::rss) downloads: i64,
    /// Of those, ones an upgrade must wait for: still on the way, or imported and not settled
    /// (an upgrade whose old file hasn't been dealt with, or a new file not scanned yet).
    pub(in crate::rss) unsettled: i64,
}

/// Downloads an upgrade waits for, as a condition on `downloads`.
pub(in crate::rss) const UNSETTLED: &str = "(state IN ('downloading', 'completed', 'transferring')
    OR (state = 'imported' AND removed_at IS NULL AND replaces <> '[]' AND retired_at IS NULL)
    OR (state = 'imported' AND removed_at IS NULL AND replaces = '[]'
        AND updated_at >= coalesce((SELECT min(last_scan_at) FROM libraries), 0)))";

pub(in crate::rss) async fn occupied(
    pool: &SqlitePool,
    target: Target,
    wanted: &Wanted,
    release: &Release,
) -> anyhow::Result<Occupied> {
    Ok(match target {
        Target::Movie(id) => {
            let files: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM media_files f JOIN movies m ON m.id = f.movie_id
                 WHERE f.missing_since IS NULL
                   AND (m.id = ? OR m.match_tmdb_id = ? OR m.arr_tmdb_id = ? OR m.tmdb_id = ?)",
            )
            .bind(wanted.movie_id)
            .bind(wanted.tmdb_id)
            .bind(wanted.tmdb_id)
            .bind(wanted.tmdb_id)
            .fetch_one(pool)
            .await?;
            let (downloads, unsettled): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT count(*), coalesce(sum({UNSETTLED}), 0) FROM downloads
                 WHERE wanted_movie_id = ? AND {IN_THE_WAY}"
            )))
            .bind(id)
            .fetch_one(pool)
            .await?;
            Occupied {
                files,
                downloads,
                unsettled,
            }
        }
        Target::Series { id, season, .. } => {
            // The episodes it covers; a season pack covers them all.
            let (pack, first, last) = match &release.episodes {
                Episodes::Standard { episodes, .. } => (
                    false,
                    episodes.iter().min().copied().unwrap_or(0),
                    episodes.iter().max().copied().unwrap_or(0),
                ),
                _ => (true, i64::MIN, i64::MAX),
            };
            let files: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM media_files f JOIN series s ON s.id = f.series_id
                 WHERE f.season = ? AND f.missing_since IS NULL
                   AND f.episode <= ? AND coalesce(f.episode_end, f.episode) >= ?
                   AND (s.id = ? OR s.match_tmdb_id = ? OR s.arr_tmdb_id = ? OR s.tmdb_id = ?
                        OR s.arr_tvdb_id = ? OR s.tvdb_id = ?)",
            )
            .bind(season)
            .bind(last)
            .bind(first)
            .bind(wanted.series_id)
            .bind(wanted.tmdb_id)
            .bind(wanted.tmdb_id)
            .bind(wanted.tmdb_id)
            .bind(wanted.tvdb_id)
            .bind(wanted.tvdb_id)
            .fetch_one(pool)
            .await?;
            let (downloads, unsettled) =
                downloads_for(pool, (id, season), (!pack).then_some((first, last))).await?;
            Occupied {
                files,
                downloads,
                unsettled,
            }
        }
    })
}

/// A download bringing the season home.
#[derive(sqlx::FromRow)]
struct Bringing {
    /// On its way, or imported and not settled.
    unsettled: bool,
    /// Taken for the season (or a part of it) as a whole: the row names no episode.
    whole: bool,
    /// A pack of several seasons, brought home one after another.
    several: bool,
    /// Where its files were put, as a JSON list of paths.
    placed: String,
}

/// The downloads that bring home the wanted series' season, or with `episodes`, the first to the
/// last of them, and how many of those are unsettled. A pack settled in the library counts for the
/// episodes it brought: one grabbed before the season had finished doesn't stand in the way of the
/// episodes that came after it.
async fn downloads_for(
    pool: &SqlitePool,
    (id, season): (i64, i64),
    only: Option<(i64, i64)>,
) -> anyhow::Result<(i64, i64)> {
    let (episode, episodes) = (
        crate::downloads::episode_in_season("d", "?2"),
        crate::downloads::episodes_for_season("d", "?2"),
    );
    let (first, last) = only.unwrap_or((i64::MIN, i64::MAX));
    let rows: Vec<Bringing> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {UNSETTLED} AS unsettled, {episode} IS NULL AND {episodes} IS NULL AS whole,
             seasons IS NOT NULL AS several, placed
         FROM downloads d
         WHERE wanted_series_id = ?1 AND {} AND {IN_THE_WAY}
           AND (?3 OR {episode} BETWEEN ?4 AND ?5
                OR ({episode} IS NULL AND ({episodes} IS NULL OR EXISTS (
                        SELECT 1 FROM json_each({episodes}) WHERE value BETWEEN ?4 AND ?5))))",
        crate::downloads::brings_season("d", "?2"),
    )))
    .bind(id)
    .bind(season)
    .bind(only.is_none())
    .bind(first)
    .bind(last)
    .fetch_all(pool)
    .await?;
    let (mut downloads, mut unsettled) = (0, 0);
    for row in rows {
        if only.is_some()
            && row.whole
            && !row.unsettled
            && let Some(brought) =
                packs::brought_whole(pool, season, row.several, &row.placed).await?
            && !brought.iter().any(|e| (first..=last).contains(e))
        {
            continue;
        }
        downloads += 1;
        unsettled += i64::from(row.unsettled);
    }
    Ok((downloads, unsettled))
}
