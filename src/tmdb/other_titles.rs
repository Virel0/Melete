//! What a title is also called, as TMDB lists it: other countries' titles, romanised ones.

use super::*;

/// One title, as TMDB lists it.
#[derive(Debug, Deserialize)]
struct Called {
    title: String,
}

/// A movie's, as `/movie/{id}/alternative_titles` lists them.
#[derive(Debug, Deserialize)]
struct MovieTitles {
    #[serde(default, deserialize_with = "null_as_default")]
    titles: Vec<Called>,
}

/// A series', as `/tv/{id}/alternative_titles` lists them.
#[derive(Debug, Deserialize)]
struct SeriesTitles {
    #[serde(default, deserialize_with = "null_as_default")]
    results: Vec<Called>,
}

impl Client {
    /// What a movie (or with `tv`, a series) is also called, in TMDB's order; `None` when TMDB
    /// has no such title. Only the id leaves the server.
    pub async fn other_titles(&self, tv: bool, id: i64) -> anyhow::Result<Option<Vec<String>>> {
        let names = |list: Vec<Called>| list.into_iter().map(|c| c.title).collect();
        if tv {
            let found: Option<SeriesTitles> = self
                .get(&format!("/tv/{id}/alternative_titles"), &[])
                .await?;
            Ok(found.map(|t| names(t.results)))
        } else {
            let found: Option<MovieTitles> = self
                .get(&format!("/movie/{id}/alternative_titles"), &[])
                .await?;
            Ok(found.map(|t| names(t.titles)))
        }
    }
}
