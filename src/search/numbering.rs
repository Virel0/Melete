//! Episode numbering by TMDB's list: absolute numbers as the season and episodes they are, a
//! batch across seasons as the seasons it holds whole, and the complete series as every season.

use super::*;

/// A show's episodes as TMDB lists them, in order and without specials: absolute number n is
/// the nth, as for files on disk (`library::absolute`).
pub(crate) async fn episode_order(
    pool: &SqlitePool,
    wanted: &Wanted,
) -> anyhow::Result<Vec<(i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT e.season, e.episode FROM episodes_in_order e
         WHERE e.season > 0 AND e.series_tmdb_id = (
             SELECT tmdb_id FROM tmdb_series
             WHERE tmdb_id = ?1 OR (?1 IS NULL AND tvdb_id = ?2) ORDER BY tmdb_id LIMIT 1)
         ORDER BY e.season, e.episode",
    )
    .bind(wanted.tmdb_id)
    .bind(wanted.tvdb_id)
    .fetch_all(pool)
    .await?)
}

/// Absolute episode numbers as one season and its episodes; why not, when they can't be.
pub(super) fn in_season(order: &[(i64, i64)], numbers: &[i64]) -> Result<(i64, Vec<i64>), String> {
    if order.is_empty() {
        return Err("TMDB's episode list for the show isn't known to map it".into());
    }
    let mut season = None;
    let mut episodes = Vec::new();
    for &n in numbers {
        let Some(&(s, e)) = usize::try_from(n - 1).ok().and_then(|i| order.get(i)) else {
            return Err(format!("TMDB lists {} episodes, not {n}", order.len()));
        };
        if season.is_some_and(|known| known != s) {
            return Err("its episodes span seasons".into());
        }
        season = Some(s);
        episodes.push(e);
    }
    season
        .map(|s| (s, episodes))
        .ok_or_else(|| "it names no episode".into())
}

/// The seasons a release numbered from the first episode holds whole, by TMDB's list: each
/// season every one of whose episodes it numbers ("001-220" across five seasons). Empty when a
/// number is past the list's end, so nothing is guessed.
pub(super) fn whole_seasons(order: &[(i64, i64)], numbers: &[i64]) -> Vec<i64> {
    let held: std::collections::BTreeSet<usize> = numbers
        .iter()
        .filter_map(|&n| usize::try_from(n - 1).ok())
        .collect();
    if held.iter().any(|&i| i >= order.len()) {
        return Vec::new();
    }
    let mut seasons: Vec<i64> = order.iter().map(|&(s, _)| s).collect();
    seasons.dedup();
    seasons
        .into_iter()
        .filter(|&season| {
            order
                .iter()
                .enumerate()
                .filter(|(_, (s, _))| *s == season)
                .all(|(i, _)| held.contains(&i))
        })
        .collect()
}

/// A release's episodes as TMDB's list numbers them: one numbered from the first episode as the
/// season and episodes it is, or, when it crosses seasons, as the seasons it holds whole; the
/// complete series as every season listed. Anything else as named. Why not, when it can't be.
pub(crate) fn in_order(order: &[(i64, i64)], episodes: &Episodes) -> Result<Episodes, String> {
    match episodes {
        Episodes::Absolute(numbers) => match in_season(order, numbers) {
            Ok((season, episodes)) => Ok(Episodes::Standard { season, episodes }),
            Err(why) => {
                let whole = whole_seasons(order, numbers);
                let spans = !order.is_empty() && numbers.len() > 1;
                if spans && !whole.is_empty() {
                    Ok(Episodes::Seasons(whole))
                } else {
                    Err(why)
                }
            }
        },
        Episodes::CompleteSeries => {
            let mut seasons: Vec<i64> = order.iter().map(|&(s, _)| s).collect();
            seasons.dedup();
            Ok(if seasons.is_empty() {
                Episodes::CompleteSeries
            } else {
                Episodes::Seasons(seasons)
            })
        }
        other => Ok(other.clone()),
    }
}

/// Whether a release, as TMDB's list numbers it ([`in_order`]), holds every season the list
/// has: the complete series, or a batch numbering every episode. What a whole series can be
/// replaced with.
pub(crate) fn holds_every_season(order: &[(i64, i64)], episodes: &Episodes) -> bool {
    let mut all: Vec<i64> = order.iter().map(|&(s, _)| s).collect();
    all.dedup();
    !all.is_empty() && matches!(in_order(order, episodes), Ok(Episodes::Seasons(s)) if s == all)
}

/// For a release numbered from the first episode: the season and episodes it is, by TMDB's
/// list.
pub(crate) async fn absolute_in_season(
    pool: &SqlitePool,
    wanted: &Wanted,
    numbers: &[i64],
) -> anyhow::Result<Result<(i64, Vec<i64>), String>> {
    Ok(in_season(&episode_order(pool, wanted).await?, numbers))
}

/// A series release's episodes as the order the series follows numbers them ([`in_order`]):
/// one numbered from the first episode is the season and episodes it maps to, or the seasons it
/// holds whole; the complete series is every season listed; any other as named. Why not, when
/// it can't be mapped.
pub(crate) async fn numbered_in_order(
    pool: &SqlitePool,
    wanted: &Wanted,
    episodes: &Episodes,
) -> anyhow::Result<Result<Episodes, String>> {
    if !matches!(episodes, Episodes::Absolute(_) | Episodes::CompleteSeries) {
        return Ok(Ok(episodes.clone()));
    }
    Ok(in_order(&episode_order(pool, wanted).await?, episodes))
}

/// An anime episode's number from the first, as fansubs name it ("Title - 1050"): its place in
/// the order followed, specials left out, and whether that order has every episode in one season.
/// None for anything else, or an episode not in it.
pub(super) async fn absolute_number(
    pool: &SqlitePool,
    wanted: &Wanted,
    target: Target,
) -> anyhow::Result<Option<(i64, bool)>> {
    let Target::Series {
        season,
        episode: Some(episode),
        ..
    } = target
    else {
        return Ok(None);
    };
    if !wanted.anime {
        return Ok(None);
    }
    let order = episode_order(pool, wanted).await?;
    let one_season = order.iter().all(|&(s, _)| s == season);
    let place = order.iter().position(|&p| p == (season, episode));
    Ok(place.and_then(|i| Some((i64::try_from(i + 1).ok()?, one_season))))
}

/// An indexer's query for an episode with its number from the first (`absolute`), still one
/// request: a search by words names it by that number ("Title 1050") in place of its season and
/// episode, which fansubs don't write. A search by season and episode is kept, unless the order
/// has every episode in one season, whose numbers ("S01E1050") no release has: then it's by
/// words with the number too. Unchanged without a number.
pub(super) fn by_absolute(
    first: Result<Vec<(&'static str, String)>, String>,
    wanted: &Wanted,
    absolute: Option<(i64, bool)>,
) -> Result<Vec<(&'static str, String)>, String> {
    let Some((number, one_season)) = absolute else {
        return first;
    };
    let mut first = first?;
    let title = without_year(wanted.titles.first().map_or("", String::as_str));
    let by_words = first.iter().any(|(k, v)| *k == "t" && v == "search");
    if !by_words && !one_season {
        return Ok(first);
    }
    first.retain(|(k, _)| *k == "cat");
    first.extend([
        ("t", "search".to_owned()),
        ("q", format!("{title} {number:02}")),
    ]);
    Ok(first)
}
