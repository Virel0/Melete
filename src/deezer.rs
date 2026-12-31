//! Deezer (api.deezer.com), for finding music to request: quick, forgiving of typos, and the
//! best known first, where MusicBrainz is often busy and doesn't know what's well known. Off
//! unless `MELETE_DEEZER_SEARCH=on`: the words searched for, and the id of what's asked for,
//! leave the server. No key and no account; the User-Agent names only Melete and its version,
//! redirects aren't followed, requests have a timeout, and answers have a size cap. With
//! Deezer switched on under Proxy, everything here goes through the proxy or not at all.
//!
//! What's wanted is still MusicBrainz's, so an artist or album found here is found there when
//! someone asks for it, by more than its name ([`matching`]).

pub mod matching;
pub mod pictures;

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use pictures::Picture;

const BASE: &str = "https://api.deezer.com";
/// Where its covers and artists' pictures are ([`pictures`]).
const IMAGES: &str = "https://cdn-images.dzcdn.net";
/// Deezer takes 50 requests in five seconds from one address; this keeps under it.
const SPACING: Duration = Duration::from_millis(110);
/// How long a request may take. MusicBrainz is asked instead when Deezer is slower.
const TIMEOUT: Duration = Duration::from_secs(8);
/// The largest answer read; 100 albums are about 100 kilobytes.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// The most results of a kind a search gives.
const LIMIT: &str = "20";
/// Deezer's code for something it doesn't have.
const NO_DATA: i64 = 800;

/// An artist, as a search or its own page gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Artist {
    /// Deezer's id.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// How many people on Deezer follow them: what tells the well-known one from another of
    /// the name.
    #[serde(rename = "nb_fan")]
    pub fans: Option<i64>,
    picture_medium: Option<String>,
}

/// An artist's name, as an album or a song gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct By {
    name: String,
}

/// An album, as a search or its own page gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Album {
    /// Deezer's id.
    pub id: i64,
    /// Its title, with its edition ("(Deluxe)") when it has one.
    pub title: String,
    /// `album`, `single`, `ep` or `compile`.
    #[serde(rename = "record_type")]
    pub kind: Option<String>,
    /// How many songs it has.
    #[serde(rename = "nb_tracks")]
    pub songs: Option<i64>,
    /// Its barcode; only its own page has it.
    #[serde(rename = "upc")]
    pub barcode: Option<String>,
    cover_medium: Option<String>,
    artist: Option<By>,
}

/// A song, as a search or its own page gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Song {
    /// Deezer's id.
    pub id: i64,
    /// Its title, with its version ("(Live)") when it has one.
    pub title: String,
    /// How long it is, in seconds.
    pub duration: Option<i64>,
    /// The code its recording has everywhere.
    pub isrc: Option<String>,
    artist: Option<By>,
    album: Option<OnAlbum>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct OnAlbum {
    title: Option<String>,
    cover_medium: Option<String>,
}

impl Artist {
    /// Their picture.
    pub fn picture(&self) -> Option<Picture> {
        Picture::at(self.picture_medium.as_deref()?)
    }
}

impl Album {
    /// Its cover.
    pub fn picture(&self) -> Option<Picture> {
        Picture::at(self.cover_medium.as_deref()?)
    }

    /// Who it's by; empty when Deezer doesn't say.
    pub fn artist(&self) -> &str {
        self.artist.as_ref().map_or("", |a| a.name.trim())
    }
}

impl Song {
    /// The cover of the album it's on.
    pub fn picture(&self) -> Option<Picture> {
        Picture::at(self.album.as_ref()?.cover_medium.as_deref()?)
    }

    /// Who it's by; empty when Deezer doesn't say.
    pub fn artist(&self) -> &str {
        self.artist.as_ref().map_or("", |a| a.name.trim())
    }

    /// The album it's on.
    pub fn album(&self) -> Option<&str> {
        self.album.as_ref()?.title.as_deref()
    }
}

#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    data: Vec<serde_json::Value>,
}

impl Listed {
    /// The rows that can be read; one that can't (a title missing, say) doesn't lose the rest.
    fn rows<T: DeserializeOwned>(listed: Option<Self>) -> Vec<T> {
        let rows = listed.map(|l| l.data).unwrap_or_default();
        rows.into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect()
    }
}

/// Deezer answers 200 with this in place of what was asked for: nothing there, too many
/// requests, or a query it can't read.
#[derive(Deserialize)]
struct Failed {
    error: Option<Why>,
}

#[derive(Deserialize)]
struct Why {
    #[serde(default)]
    code: i64,
}

/// A Deezer client that keeps under Deezer's limit.
pub struct Client {
    http: crate::proxy::Http,
    base: String,
    images: String,
    next: Mutex<Instant>,
    spacing: Duration,
}

/// The client the whole server shares, so together its requests keep under the limit; None
/// when it can't be built. Whether it may be used is the setting's to say, asked each time
/// ([`crate::settings::deezer_search`]).
pub fn shared() -> Option<Arc<Client>> {
    static SHARED: OnceLock<Option<Arc<Client>>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            Client::with_bases(BASE.into(), IMAGES.into(), SPACING)
                .ok()
                .map(Arc::new)
        })
        .clone()
}

/// What was typed, as Deezer's search reads it: without the quotes and colons it takes for
/// its own query language (`artist:"…"`).
fn plain(words: &str) -> String {
    let words = words.replace(['"', ':'], " ");
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why a request failed, without its address.
fn failed(err: reqwest::Error) -> anyhow::Error {
    anyhow::anyhow!("Deezer: {}", crate::proxy::said(err))
}

/// What a successful answer says, up to `most` bytes.
async fn body(mut response: reqwest::Response, most: usize) -> anyhow::Result<Vec<u8>> {
    let status = response.status();
    anyhow::ensure!(status.is_success(), "Deezer answered {status}");
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        anyhow::ensure!(
            body.len() + chunk.len() <= most,
            "Deezer's answer was too large"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

impl Client {
    /// A client for `base` and its `images`, with its own spacing.
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP client can't be built.
    pub fn with_bases(base: String, images: String, spacing: Duration) -> anyhow::Result<Self> {
        let http = crate::proxy::Http::new(crate::proxy::Service::Deezer, |b| {
            b.timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
        })?;
        Ok(Self {
            http,
            base,
            images,
            next: Mutex::new(Instant::now()),
            spacing,
        })
    }

    /// Artists for `words`, as Deezer ranks them.
    pub async fn artists(&self, words: &str) -> anyhow::Result<Vec<Artist>> {
        self.search("artist", words).await
    }

    /// Albums for `words` (a title, an artist, or both), as Deezer ranks them.
    pub async fn albums(&self, words: &str) -> anyhow::Result<Vec<Album>> {
        self.search("album", words).await
    }

    /// Songs for `words` (a title, an artist, or both), as Deezer ranks them.
    pub async fn songs(&self, words: &str) -> anyhow::Result<Vec<Song>> {
        self.search("track", words).await
    }

    /// The artist with this id; None when Deezer has none.
    pub async fn artist(&self, id: i64) -> anyhow::Result<Option<Artist>> {
        self.read(&format!("artist/{id}"), &[]).await
    }

    /// The album with this id, with its barcode; None when Deezer has none.
    pub async fn album(&self, id: i64) -> anyhow::Result<Option<Album>> {
        self.read(&format!("album/{id}"), &[]).await
    }

    /// The song with this id; None when Deezer has none.
    pub async fn song(&self, id: i64) -> anyhow::Result<Option<Song>> {
        self.read(&format!("track/{id}"), &[]).await
    }

    /// An artist's albums, singles and EPs, 100 at most.
    pub async fn artist_albums(&self, id: i64) -> anyhow::Result<Vec<Album>> {
        let listed = self
            .read(&format!("artist/{id}/albums"), &[("limit", "100")])
            .await?;
        Ok(Listed::rows(listed))
    }

    async fn search<T: DeserializeOwned>(&self, kind: &str, words: &str) -> anyhow::Result<Vec<T>> {
        let words = plain(words);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let query = [("q", words.as_str()), ("limit", LIMIT)];
        let listed = self.read(&format!("search/{kind}"), &query).await?;
        Ok(Listed::rows(listed))
    }

    /// What's at `path`, at its turn; None when Deezer has nothing there. Errors never say the
    /// address, which has the words searched for.
    async fn read<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> anyhow::Result<Option<T>> {
        let url = reqwest::Url::parse(&format!("{}/{path}", self.base))?;
        let url = match query {
            [] => url,
            query => reqwest::Url::parse_with_params(url.as_str(), query)?,
        };
        {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            if *next > now {
                tokio::time::sleep(*next - now).await;
            }
            *next = Instant::now() + self.spacing;
        }
        let response = self.http.get(url).send().await.map_err(failed)?;
        let body = body(response, MAX_BYTES).await?;
        let unreadable = || anyhow::anyhow!("Deezer's answer couldn't be read");
        let said: Failed = serde_json::from_slice(&body).map_err(|_| unreadable())?;
        match said.error {
            Some(why) if why.code == NO_DATA => Ok(None),
            Some(why) => anyhow::bail!("Deezer answered with error {}", why.code),
            None => serde_json::from_slice(&body)
                .map(Some)
                .map_err(|_| unreadable()),
        }
    }
}

#[cfg(test)]
pub mod testing;

#[cfg(test)]
mod tests;
