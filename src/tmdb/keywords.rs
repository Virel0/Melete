//! A title's keywords, as TMDB lists them: short English phrases for its subjects, settings and
//! themes (`heist`, `1920s`, `time loop`).

use super::*;

/// A keyword as TMDB names it.
#[derive(Debug, Deserialize)]
struct Keyword {
    name: String,
}

/// A movie's keywords, as `/movie/{id}/keywords` lists them.
#[derive(Debug, Deserialize)]
struct MovieKeywords {
    #[serde(default, deserialize_with = "null_as_default")]
    keywords: Vec<Keyword>,
}

/// A series' keywords, as `/tv/{id}/keywords` lists them.
#[derive(Debug, Deserialize)]
struct SeriesKeywords {
    #[serde(default, deserialize_with = "null_as_default")]
    results: Vec<Keyword>,
}

impl Client {
    /// A movie's (or with `tv`, a series') keywords in TMDB's order; `None` when TMDB has no
    /// such title. Keywords are English only, so they're asked for in English; only the id
    /// leaves the server.
    pub async fn keywords(&self, tv: bool, id: i64) -> anyhow::Result<Option<Vec<String>>> {
        let names = |list: Vec<Keyword>| list.into_iter().map(|k| k.name).collect();
        if tv {
            let found: Option<SeriesKeywords> =
                self.get(&format!("/tv/{id}/keywords"), &[]).await?;
            Ok(found.map(|k| names(k.results)))
        } else {
            let found: Option<MovieKeywords> =
                self.get(&format!("/movie/{id}/keywords"), &[]).await?;
            Ok(found.map(|k| names(k.keywords)))
        }
    }
}
