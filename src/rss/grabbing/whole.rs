//! Grabbing a pack of the whole show from a season's search: the complete series, or a batch
//! numbering every episode TMDB lists, taken for every monitored season it adds to. When none
//! holds every season, as when a batch of a show still airing stops short of its latest ones,
//! the pack holding most of what's missing.

use super::*;

/// Of the packs that don't hold every season, those holding this share of what the one holding
/// the most does are tried, best release first: a few episodes more aren't worth a poorer one.
const NEARLY_AS_MUCH: (usize, usize) = (9, 10);

/// Grabs the best accepted result of the search for `target` (a season) that holds every season
/// TMDB lists for the show, as [`grab_best`] grabs any: taken for each monitored season it adds
/// missing episodes or better copies to (`packs::part_of_seasons`), each file it replaces going
/// to the trash only once its successor is in place. With none, the best of those that hold the
/// most missing episodes, when that's half of them or more, across two seasons at least; the
/// seasons it doesn't hold are left to searches of their own. Grabs nothing when no result does.
pub(crate) async fn grab_whole_show(
    pool: &SqlitePool,
    pipeline: &Pipeline,
    target: Target,
    search_id: i64,
    grabbed: &mut Vec<Grabbed>,
) -> anyhow::Result<Said> {
    let _choosing = CHOOSING.lock().await;
    let mut said = Said::default();
    let Some(wanted) = search::load_wanted(pool, target).await? else {
        return Ok(said);
    };
    if crate::runtime_checks::stopped(pool, crate::runtime_checks::title_of(target)).await? {
        return Ok(said);
    }
    let order = search::episode_order(pool, &wanted).await?;
    let mut releases = accepted(pool, search_id).await?;
    dual_audio_first(&mut releases, &wanted);
    let (mut packs, others): (Vec<_>, Vec<_>) = releases.into_iter().partition(|(_, title, _)| {
        search::holds_every_season(&order, &release::parse(title).episodes)
    });
    packs.extend(holding_most(pool, target, &order, others).await?);
    grab_first(pool, pipeline, (target, &wanted), packs, grabbed, &mut said).await?;
    Ok(said)
}

/// Of `releases`, in their order, the packs of several seasons that hold about the most of the
/// show's missing episodes ([`NEARLY_AS_MUCH`]), when that's at least half of them, from two
/// seasons or more.
async fn holding_most(
    pool: &SqlitePool,
    target: Target,
    order: &[(i64, i64)],
    releases: Vec<(i64, String, String)>,
) -> anyhow::Result<Vec<(i64, String, String)>> {
    let Target::Series { id, .. } = target else {
        return Ok(Vec::new());
    };
    let mut missing: Vec<(i64, usize)> = Vec::new();
    for season in crate::progress::seasons(pool, id).await? {
        if season.season > 0 && season.monitored {
            let episodes = packs::missing_episodes(pool, id, season.season).await?;
            missing.push((season.season, episodes.len()));
        }
    }
    let all: usize = missing.iter().map(|(_, n)| n).sum();
    // How many missing episodes a release holds; none for one of fewer than two such seasons.
    let held = |title: &str| {
        let Ok(Episodes::Seasons(seasons)) =
            search::in_order(order, &release::parse(title).episodes)
        else {
            return 0;
        };
        let adds: Vec<usize> = (missing.iter())
            .filter(|(season, n)| *n > 0 && seasons.contains(season))
            .map(|(_, n)| *n)
            .collect();
        if adds.len() < 2 { 0 } else { adds.iter().sum() }
    };
    let counted: Vec<(usize, _)> = (releases.into_iter())
        .map(|release| (held(&release.1), release))
        .collect();
    let most = counted.iter().map(|(n, _)| *n).max().unwrap_or(0);
    if most == 0 || most * 2 < all {
        return Ok(Vec::new());
    }
    let (share, of) = NEARLY_AS_MUCH;
    Ok(counted
        .into_iter()
        .filter(|(n, _)| n * of >= most * share)
        .map(|(_, release)| release)
        .collect())
}
