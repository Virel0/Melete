//! MangaUpdates (mangaupdates.com), for finding manga series to request. Off unless
//! `MELETE_MANGAUPDATES=on`: the words searched for, and the id of a series asked for, leave the
//! server, so asking is a choice, not a default. No key and no account; the User-Agent names
//! only Melete and its version, redirects aren't followed, requests keep to one a second and
//! have a timeout, and answers have a size cap.
//!
//! A search gives series: MangaUpdates' id for each, its title, type and year. A series asked
//! for is looked up once a week at most for its volume count, whether it's complete, and a
//! coloured edition MangaUpdates lists as a series of its own. What was found is kept
//! (`mangaupdates_series`); series no request or wanted comic names are forgotten
//! [`KEPT_FOR`] after they were last listed.

mod kept;

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

pub use kept::*;

const BASE: &str = "https://api.mangaupdates.com/v1";
/// A little over a second between requests.
const SPACING: Duration = Duration::from_millis(1100);
/// The largest answer read.
const MAX_BYTES: usize = 4 * 1024 * 1024;
/// The most series a search gives.
const LIMIT: usize = 20;

/// A series a search found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: i64,
    pub title: String,
    /// Manga, Manhwa, Manhua, Novel and so on.
    pub kind: Option<String>,
    pub year: Option<i64>,
}

/// What a series' own page says.
#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub id: i64,
    pub title: String,
    /// How many volumes it has, when its status says.
    pub volumes: Option<i64>,
    /// Whether it's complete: no new volumes will come.
    pub complete: bool,
    /// A coloured edition listed as a series of its own: its id and title.
    pub coloured: Option<(i64, String)>,
}

/// A MangaUpdates client that keeps to one request a second.
pub struct Client {
    http: crate::proxy::Http,
    base: String,
    next: Mutex<Instant>,
    spacing: Duration,
}

#[derive(Deserialize)]
struct SearchAnswer {
    #[serde(default)]
    results: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    record: Record,
}

#[derive(Deserialize)]
struct Record {
    series_id: i64,
    #[serde(default)]
    title: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    year: Option<String>,
}

#[derive(Deserialize)]
struct Series {
    series_id: i64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    completed: bool,
    #[serde(default)]
    related_series: Vec<Related>,
}

#[derive(Deserialize)]
struct Related {
    #[serde(default)]
    relation_type: String,
    related_series_id: i64,
    #[serde(default)]
    related_series_name: String,
}

/// The client the whole server shares, so every request keeps to one a second; None when it
/// can't be built. Whether it may be used is the setting's to say, asked each time
/// ([`crate::settings::mangaupdates`]).
pub fn shared() -> Option<Arc<Client>> {
    static SHARED: OnceLock<Option<Arc<Client>>> = OnceLock::new();
    SHARED
        .get_or_init(|| Client::new().ok().map(Arc::new))
        .clone()
}

impl Client {
    /// A client for api.mangaupdates.com.
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP client can't be built.
    pub fn new() -> anyhow::Result<Self> {
        Self::with_base(BASE.into(), SPACING)
    }

    /// A client for another address, with its own spacing (for tests).
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP client can't be built.
    pub fn with_base(base: String, spacing: Duration) -> anyhow::Result<Self> {
        let http = crate::proxy::Http::new(crate::proxy::Service::MangaUpdates, |b| {
            b.timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
        })?;
        Ok(Self {
            http,
            base,
            next: Mutex::new(Instant::now()),
            spacing,
        })
    }

    /// Series whose title matches `words`, as MangaUpdates ranks them; one with no title is
    /// left out.
    pub async fn search(&self, words: &str) -> anyhow::Result<Vec<Found>> {
        let body = serde_json::json!({"search": words, "stype": "title", "perpage": LIMIT});
        let answer: SearchAnswer = self
            .send(
                self.http
                    .post(format!("{}/series/search", self.base))
                    .json(&body),
            )
            .await?;
        Ok(answer
            .results
            .into_iter()
            .filter_map(|hit| {
                let r = hit.record;
                let title = r.title.trim();
                (r.series_id > 0 && fits(title)).then(|| Found {
                    id: r.series_id,
                    title: title.to_owned(),
                    kind: r.kind.filter(|k| !k.trim().is_empty()),
                    year: r.year.and_then(|y| y.trim().parse().ok()),
                })
            })
            .collect())
    }

    /// Series `id`'s volume count, whether it's complete, and its coloured edition.
    pub async fn details(&self, id: i64) -> anyhow::Result<Details> {
        let series: Series = self
            .send(self.http.get(format!("{}/series/{id}", self.base)))
            .await?;
        anyhow::ensure!(
            series.series_id == id,
            "MangaUpdates answered for another series"
        );
        // A coloured edition is listed as an alternate version, or (as MangaUpdates mostly
        // lists one) as a spin-off of the series; an alternate version comes first.
        let coloured_as = |kind: &str| {
            series.related_series.iter().find_map(|r| {
                let name = r.related_series_name.trim();
                (r.relation_type == kind
                    && r.related_series_id > 0
                    && fits(name)
                    && crate::books::colour::says_coloured(name))
                .then(|| (r.related_series_id, name.to_owned()))
            })
        };
        let coloured = coloured_as("Alternate Version").or_else(|| coloured_as("Spin-Off"));
        Ok(Details {
            id,
            title: series.title.trim().to_owned(),
            volumes: volumes(&series.status),
            complete: series.completed,
            coloured,
        })
    }

    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        request: crate::proxy::Request,
    ) -> anyhow::Result<T> {
        self.wait_turn().await;
        let mut response = request
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| anyhow::anyhow!("MangaUpdates: {}", crate::proxy::said(err)))?;
        anyhow::ensure!(
            response.status().is_success(),
            "MangaUpdates answered {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| anyhow::anyhow!("MangaUpdates: {}", crate::proxy::said(err)))?
        {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= MAX_BYTES,
                "MangaUpdates' answer is too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|err| anyhow::anyhow!("MangaUpdates' answer: {err}"))
    }

    async fn wait_turn(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep(*next - now).await;
        }
        *next = Instant::now() + self.spacing;
    }
}

/// Whether a title is one kept: 1 to 300 characters.
fn fits(title: &str) -> bool {
    (1..=300).contains(&title.chars().count())
}

/// The volume count a series' status gives: "42 Volumes (Ongoing)", "1 Volume (Complete)".
/// Of several lines (a status per language), the first that says.
fn volumes(status: &str) -> Option<i64> {
    status.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let count: i64 = words.next()?.parse().ok()?;
        words
            .next()?
            .to_ascii_lowercase()
            .starts_with("volume")
            .then_some(count)
    })
}

#[cfg(test)]
pub mod testing;

#[cfg(test)]
mod tests;
