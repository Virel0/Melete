//! The turned-on indexers, and the parameters each is asked a search with.

use super::*;

pub(crate) async fn enabled_indexers(pool: &SqlitePool) -> anyhow::Result<Vec<IndexerRow>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        name: String,
        url: String,
        api_key: String,
        categories: String,
        movie: String,
        tv: String,
        kind: String,
        proxy: bool,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, url, api_key, categories, movie_search_params AS movie,
                tv_search_params AS tv, kind, proxy
         FROM indexers WHERE enabled = 1 AND turned_off = 0 ORDER BY name, id",
    )
    .fetch_all(pool)
    .await?;
    let sealing = crate::secrets::sealing(pool).await?;
    rows.into_iter()
        .map(
            |Row {
                 id,
                 name,
                 url,
                 api_key,
                 categories,
                 movie,
                 tv,
                 kind,
                 proxy,
             }| {
                Ok(IndexerRow {
                    id,
                    proxy,
                    name,
                    url,
                    api_key: crate::secrets::from_store(
                        sealing,
                        crate::secrets::INDEXER_KEY,
                        &api_key,
                    )?,
                    kind: torznab::Kind::parse(&kind).ok_or_else(|| {
                        anyhow::anyhow!("indexer {id} is of an unknown kind {kind:?}")
                    })?,
                    categories: serde_json::from_str(&categories)?,
                    movie_params: serde_json::from_str(&movie)?,
                    tv_params: serde_json::from_str(&tv)?,
                })
            },
        )
        .collect()
}

/// The plain-text searches a season search also makes, on every indexer, for packs whose names
/// don't number the season: "Title complete" for a complete-series pack, and for anime "Title
/// batch", as batches numbered from the first episode ("Title 001-220") are named. Their results
/// are judged with the season search's own, as packs holding the season or not. None for a
/// movie or an episode, or when the indexer isn't asked at all.
pub(super) fn pack_queries(
    indexer: &IndexerRow,
    wanted: &Wanted,
    target: Target,
) -> Vec<Vec<(&'static str, String)>> {
    let Target::Series { episode: None, .. } = target else {
        return Vec::new();
    };
    let Ok(first) = params(indexer, wanted, target) else {
        return Vec::new();
    };
    let Some((_, categories)) = first.into_iter().find(|(k, _)| *k == "cat") else {
        return Vec::new();
    };
    let title = without_year(
        wanted
            .titles
            .first()
            .map(String::as_str)
            .unwrap_or_default(),
    );
    let mut words = vec!["complete"];
    if wanted.anime {
        words.push("batch");
    }
    words
        .into_iter()
        .map(|word| {
            vec![
                ("cat", categories.clone()),
                ("t", "search".into()),
                ("q", format!("{title} {word}")),
            ]
        })
        .collect()
}

/// A season search's query for the show with no season: a TV search by id or title without
/// `season`, or the title alone in plain text, for a pack of the whole show whose name numbers
/// no season ("Show S01-S05" where an indexer filters by season). None when the indexer isn't
/// asked at all, or for a movie or an episode.
pub(crate) fn show_query(
    indexer: &IndexerRow,
    wanted: &Wanted,
    target: Target,
) -> Option<Vec<(&'static str, String)>> {
    let Target::Series { episode: None, .. } = target else {
        return None;
    };
    let mut query = params(indexer, wanted, target).ok()?;
    query.retain(|(key, _)| *key != "season");
    if query.contains(&("t", "search".into())) {
        let title = without_year(
            wanted
                .titles
                .first()
                .map(String::as_str)
                .unwrap_or_default(),
        )
        .to_owned();
        query.retain(|(key, _)| *key != "q");
        query.push(("q", title));
    }
    Some(query)
}

/// The Torznab query for one indexer: by id where it takes one, else by title.
pub(super) fn params(
    indexer: &IndexerRow,
    wanted: &Wanted,
    target: Target,
) -> Result<Vec<(&'static str, String)>, String> {
    let title = wanted.titles.first().cloned().unwrap_or_default();
    let (range, kind, supported) = match target {
        Target::Movie(_) => (2000..3000, "movie", &indexer.movie_params),
        Target::Series { .. } => (5000..6000, "TV", &indexer.tv_params),
    };
    let categories: Vec<String> = indexer
        .categories
        .iter()
        .filter(|c| range.contains(*c))
        .map(i64::to_string)
        .collect();
    if categories.is_empty() {
        return Err(format!("it has no {kind} categories"));
    }
    let takes = |param: &str| supported.iter().any(|p| p == param);
    let mut params = vec![("cat", categories.join(","))];
    match target {
        Target::Movie(_) => {
            let imdb = wanted
                .imdb_id
                .as_deref()
                .map(|i| i.trim_start_matches("tt").to_owned());
            if let (true, Some(imdb)) = (takes("imdbid"), imdb) {
                params.extend([("t", "movie".into()), ("imdbid", imdb)]);
            } else if let (true, Some(tmdb)) = (takes("tmdbid"), wanted.tmdb_id) {
                params.extend([("t", "movie".into()), ("tmdbid", tmdb.to_string())]);
            } else {
                let q = match wanted.year {
                    Some(year) => format!("{title} {year}"),
                    None => title,
                };
                let t = if takes("q") { "movie" } else { "search" };
                params.extend([("t", t.into()), ("q", q)]);
            }
        }
        Target::Series {
            season, episode, ..
        } => {
            let numbered = takes("season") && (episode.is_none() || takes("ep"));
            match (takes("tvdbid"), wanted.tvdb_id, numbered) {
                (true, Some(tvdb), true) => {
                    params.extend([("t", "tvsearch".into()), ("tvdbid", tvdb.to_string())])
                }
                _ if takes("q") && numbered => {
                    params.extend([("t", "tvsearch".into()), ("q", title.clone())])
                }
                _ => {
                    // No numbered search: put the numbers in the text, as release names have them.
                    let numbers = match episode {
                        Some(e) => format!("S{season:02}E{e:02}"),
                        None => format!("S{season:02}"),
                    };
                    params.extend([("t", "search".into()), ("q", format!("{title} {numbers}"))]);
                    return Ok(params);
                }
            }
            params.push(("season", season.to_string()));
            if let Some(e) = episode {
                params.push(("ep", e.to_string()));
            }
        }
    }
    Ok(params)
}
