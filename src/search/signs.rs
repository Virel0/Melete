//! Signs that a release isn't what its name says, from elsewhere than the name: the ids the
//! indexer gives with it, and when TMDB says an episode airs.

use super::*;

/// Days before an episode airs from which a release of it is taken: some are out a little early,
/// and dates differ by region.
const EARLY_DAYS: i64 = 3;

/// Why the indexer's ids say a release is another title. One id that's the title's own settles
/// it, whatever the others say.
pub(crate) fn other_title(item: &torznab::Item, wanted: &Wanted) -> Option<String> {
    let bare = |id: &str| {
        id.trim_start_matches("tt")
            .trim_start_matches('0')
            .to_owned()
    };
    let number = |id: Option<i64>| id.map(|id| id.to_string());
    let imdb = |id: &Option<String>| id.as_deref().map(bare);
    let ids = [
        ("IMDb tt", imdb(&item.imdb_id), imdb(&wanted.imdb_id)),
        ("TVDB ", number(item.tvdb_id), number(wanted.tvdb_id)),
        ("TMDB ", number(item.tmdb_id), number(wanted.tmdb_id)),
    ];
    let mut other = None;
    for (site, given, own) in ids {
        let (Some(given), Some(own)) = (given, own) else {
            continue;
        };
        if given == own {
            return None;
        }
        other.get_or_insert_with(|| format!("the indexer says it's {site}{given}, not {own}"));
    }
    other
}

/// Why a release can't be real yet: TMDB says the last of the episodes it holds (`place`, as
/// season, first and last), or for a season searched for its first, airs well after today. One
/// without a date isn't judged, nor is a film ([`refusal`] does that).
pub(super) async fn unaired(
    pool: &SqlitePool,
    wanted: &Wanted,
    target: Target,
    place: Option<(i64, i64, i64)>,
) -> sqlx::Result<Option<String>> {
    let (season, first, last) = match (target, place) {
        (Target::Movie(_), _) => return Ok(None),
        (_, Some(place)) => place,
        (Target::Series { season, .. }, None) => (season, 1, 1),
    };
    let airs: Option<String> = sqlx::query_scalar(
        "SELECT max(e.air_date) FROM episodes_in_order e
         WHERE e.season = ?3 AND e.episode BETWEEN ?4 AND ?5 AND e.series_tmdb_id = (
             SELECT tmdb_id FROM tmdb_series
             WHERE tmdb_id = ?1 OR (?1 IS NULL AND tvdb_id = ?2) ORDER BY tmdb_id LIMIT 1)
         HAVING max(e.air_date) > date('now', '+' || ?6 || ' days')",
    )
    .bind(wanted.tmdb_id)
    .bind(wanted.tvdb_id)
    .bind(season)
    .bind(first)
    .bind(last)
    .bind(EARLY_DAYS)
    .fetch_optional(pool)
    .await?
    .flatten();
    Ok(airs.map(|day| format!("it airs on {day}; a release this early is most likely a fake")))
}

#[cfg(test)]
mod tests;
