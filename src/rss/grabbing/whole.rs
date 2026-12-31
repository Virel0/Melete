//! Grabbing a pack of the whole show from a season's search: the complete series, or a batch
//! numbering every episode TMDB lists, taken for every monitored season it adds to.

use super::*;

/// Grabs the best accepted result of the search for `target` (a season) that holds every season
/// TMDB lists for the show, as [`grab_best`] grabs any: taken for each monitored season it adds
/// missing episodes or better copies to (`packs::part_of_seasons`), each file it replaces going
/// to the trash only once its successor is in place. Grabs nothing when no result holds the
/// whole show.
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
    let mut whole = accepted(pool, search_id).await?;
    whole.retain(|(_, title, _)| {
        search::holds_every_season(&order, &release::parse(title).episodes)
    });
    dual_audio_first(&mut whole, &wanted);
    grab_first(pool, pipeline, (target, &wanted), whole, grabbed, &mut said).await?;
    Ok(said)
}
