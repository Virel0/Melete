//! Packs of several seasons: taken for every monitored season they add to, or, as an admin
//! chooses, to replace the whole series.

use super::*;

/// The part of a pack of several seasons to take: [`part_of`] `season`, the one searched for,
/// and with it the pack's other seasons it adds to, each taken as [`part_of`] takes the season
/// (missing episodes and better copies), so the pack is downloaded once for all of them. A file
/// it replaces goes to the trash only once the whole pack is in and its successor is in place
/// (`upgrades::retire`). Why not, when it adds nothing to `season`.
pub(crate) async fn part_of_seasons(
    pool: &SqlitePool,
    wanted_series_id: i64,
    season: i64,
    seasons: &[i64],
    wanted: &Wanted,
    release: &Release,
    decision: &serde_json::Value,
) -> anyhow::Result<Result<Part, String>> {
    let pack = Pack {
        wanted_series_id,
        wanted,
        release,
        decision,
    };
    seasons_taking(pool, &pack, season, seasons, Taking::Better).await
}

/// Replacing the whole series with a pack holding `seasons`: every episode it holds of each
/// monitored season, each file there replaced whatever the profile says, but for files holding
/// several episodes or outside the title's own folder, which stay. Why not, when it adds
/// nothing to `season`.
pub(crate) async fn whole_series(
    pool: &SqlitePool,
    wanted_series_id: i64,
    season: i64,
    seasons: &[i64],
    wanted: &Wanted,
    release: &Release,
    decision: &serde_json::Value,
) -> anyhow::Result<Result<Part, String>> {
    let pack = Pack {
        wanted_series_id,
        wanted,
        release,
        decision,
    };
    seasons_taking(pool, &pack, season, seasons, Taking::Everything).await
}

async fn seasons_taking(
    pool: &SqlitePool,
    pack: &Pack<'_>,
    season: i64,
    seasons: &[i64],
    taking: Taking,
) -> anyhow::Result<Result<Part, String>> {
    let mut part = match part_taking(pool, pack, season, taking).await? {
        Ok(part) => part,
        Err(why) => return Ok(Err(why)),
    };
    for &other in seasons.iter().filter(|s| **s != season) {
        if !monitored(pool, pack.wanted_series_id, other).await? {
            continue;
        }
        if let Ok(taken) = part_taking(pool, pack, other, taking).await? {
            part.replaces.extend(taken.replaces);
            part.others.push((other, taken.episodes));
        }
    }
    Ok(Ok(part))
}

/// The seasons of a pack of several besides `season`, each monitored one it adds missing
/// episodes to with those episodes, for a pack brought home before for one season only and
/// opened again: as [`part_of`] would take them, less any it would take as an upgrade, since
/// that download's replaced files may already have been dealt with.
pub(crate) async fn others_of(
    pool: &SqlitePool,
    wanted_series_id: i64,
    season: i64,
    seasons: &[i64],
    wanted: &Wanted,
    release: &Release,
    decision: &serde_json::Value,
) -> anyhow::Result<Vec<(i64, Vec<i64>)>> {
    let mut others = Vec::new();
    for &other in seasons.iter().filter(|s| **s != season) {
        if !monitored(pool, wanted_series_id, other).await? {
            continue;
        }
        if let Ok(taken) = part_of(pool, wanted_series_id, other, wanted, release, decision).await?
        {
            let upgrades: Vec<i64> = taken.replaces.iter().filter_map(|r| r.episode).collect();
            let missing: Vec<i64> = taken
                .episodes
                .into_iter()
                .filter(|e| !upgrades.contains(e))
                .collect();
            if !missing.is_empty() {
                others.push((other, missing));
            }
        }
    }
    Ok(others)
}

/// Whether the series' season is monitored (a season not listed is, as the series is).
async fn monitored(pool: &SqlitePool, wanted_series_id: i64, season: i64) -> sqlx::Result<bool> {
    let set: Option<bool> = sqlx::query_scalar(
        "SELECT monitored = 1 FROM wanted_seasons WHERE wanted_series_id = ? AND season = ?",
    )
    .bind(wanted_series_id)
    .bind(season)
    .fetch_optional(pool)
    .await?;
    Ok(set.unwrap_or(true))
}
