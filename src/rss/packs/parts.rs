//! A part of a season ("Season 3 Part 2", "S03 Cour 2"): a pack holding some of the season's
//! episodes, which ones its name doesn't say. It never counts as the whole season, and the
//! season's other parts don't stand in its way.

use super::*;

/// A download bringing the season home.
#[derive(sqlx::FromRow)]
struct ForSeason {
    title: String,
    /// On its way, or imported and not settled.
    unsettled: bool,
    /// Where its files were put, as a JSON list of paths.
    placed: String,
}

/// The part a release name gives of `season`, if it's one.
pub(in crate::rss) fn part_named(season: i64, title: &str) -> Option<i64> {
    match release::parse(title).episodes {
        Episodes::SeasonPart { season: s, part } if s == season => Some(part),
        _ => None,
    }
}

/// How part `part` of `season` may be grabbed for the season, or why not:
/// - a download of the same part on its way or not settled holds it up;
/// - the same part brought in before: taken as a pack is ([`Taking::PartBetter`]), but only for
///   the episodes that download brought, so it replaces no other part's files;
/// - nothing of the season here, or only downloads of its other parts: new;
/// - otherwise (files on disk, single episodes or a pack on their way): taken for the season's
///   missing episodes only ([`Taking::Missing`]), none of the files there replaced.
pub(in crate::rss) async fn part_kind(
    pool: &SqlitePool,
    (wanted_series_id, season, part): (i64, i64, i64),
    wanted: &Wanted,
    release: &Release,
    decision: &serde_json::Value,
) -> anyhow::Result<Result<Kind, String>> {
    let downloads: Vec<ForSeason> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT title, {UNSETTLED} AS unsettled, placed FROM downloads d
         WHERE wanted_series_id = ?1 AND {} AND state <> 'failed'",
        crate::downloads::brings_season("d", "?2"),
    )))
    .bind(wanted_series_id)
    .bind(season)
    .fetch_all(pool)
    .await?;
    let (same, others): (Vec<&ForSeason>, Vec<&ForSeason>) = downloads
        .iter()
        .partition(|d| part_named(season, &d.title) == Some(part));
    if same.iter().any(|d| d.unsettled) {
        return Ok(Err(format!(
            "part {part} of season {season} is on its way already or not yet in the library"
        )));
    }
    let pack = Pack {
        wanted_series_id,
        wanted,
        release,
        decision,
    };
    if !same.is_empty() {
        let own = brought(pool, wanted, season, &same).await?;
        if own.is_empty() {
            return Ok(Err(format!(
                "part {part} of season {season} was brought in already"
            )));
        }
        return Ok(
            match part_taking(pool, &pack, season, Taking::PartBetter).await? {
                Ok(taken) => within(taken, &own).map(Kind::Part).ok_or_else(|| {
                    format!(
                        "part {part} of season {season} is here, and this release would replace \
                         none of its files"
                    )
                }),
                Err(why) => Err(why),
            },
        );
    }
    let only_other_parts = others
        .iter()
        .all(|d| part_named(season, &d.title).is_some());
    if only_other_parts && files_in(pool, wanted, season).await?.is_empty() {
        return Ok(Ok(Kind::New));
    }
    Ok(part_taking(pool, &pack, season, Taking::Missing)
        .await?
        .map(Kind::Part))
}

/// The episodes of `season` the files `downloads` put in the library hold, gone since or not.
async fn brought(
    pool: &SqlitePool,
    wanted: &Wanted,
    season: i64,
    downloads: &[&ForSeason],
) -> anyhow::Result<Vec<i64>> {
    let mut placed = std::collections::HashSet::new();
    for d in downloads {
        placed.extend(serde_json::from_str::<Vec<std::path::PathBuf>>(&d.placed)?);
    }
    let files: Vec<(String, String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT l.path, f.rel_path, f.episode, f.episode_end
         FROM media_files f JOIN series s ON s.id = f.series_id
         JOIN libraries l ON l.id = f.library_id
         WHERE f.season = ?2
           AND (s.id = ?1 OR s.match_tmdb_id = ?3 OR s.arr_tmdb_id = ?3 OR s.tmdb_id = ?3
                OR s.arr_tvdb_id = ?4 OR s.tvdb_id = ?4)",
    )
    .bind(wanted.series_id)
    .bind(season)
    .bind(wanted.tmdb_id)
    .bind(wanted.tvdb_id)
    .fetch_all(pool)
    .await?;
    let mut episodes: Vec<i64> = files
        .into_iter()
        .filter(|(root, rel, ..)| placed.contains(&std::path::Path::new(root).join(rel)))
        .filter_map(|(.., first, last)| Some(first?..=last.or(first)?))
        .flatten()
        .collect();
    episodes.sort_unstable();
    episodes.dedup();
    Ok(episodes)
}

/// A pack's part narrowed to the episodes in `own`; None when it takes none of them.
fn within(mut taken: Part, own: &[i64]) -> Option<Part> {
    taken.episodes.retain(|e| own.contains(e));
    taken
        .replaces
        .retain(|r| r.episode.is_some_and(|e| own.contains(&e)));
    taken.kept.retain(|e| own.contains(e));
    taken.on_the_way.retain(|e| own.contains(e));
    (!taken.episodes.is_empty()).then_some(taken)
}
