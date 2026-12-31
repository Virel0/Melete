//! The one module that asks the styled subtitles feed anything: an AnimeTosho-style JSON feed
//! at the address an admin entered (`MELETE_STYLED_SUBTITLES_FEED`), never a built-in one.
//!
//! Two questions are asked: a search by words (`?q=<series> <episode>`), answered with a list of
//! releases, and one release's files (`?show=torrent&id=<id>`), each with the tracks and fonts
//! taken out of it as attachments. Then a subtitle track, and its fonts once it fits, are
//! downloaded, xz-packed or as they are. Answers are read leniently and fail closed: a release,
//! file or attachment with a field missing or of another type is skipped, never guessed at.
//!
//! Only https is spoken. Downloads go only to the entered address and to the places (scheme,
//! host and port) that answer about a release itself names for its attachments, kept for that
//! answer alone; every redirect is checked against the same list, at most three. Those other
//! places must be public: never an address, this machine or a private network, checked again
//! when each connection is made ([`guard`]). Each request has a timeout and each answer a size
//! cap, xz unpacking a memory cap too; the User-Agent is Melete's and nothing else about the
//! household is sent. The feed goes through the proxy when that's switched on for it.
//!
//! Written from the feed format's public documentation and other software that reads it; not
//! yet checked against a live feed.

use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

use reqwest::Url;
use serde_json::Value;

/// How long a question may take.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a download may take (fonts can be large).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// The largest answer to a question.
const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// Redirects followed at most.
const REDIRECTS: usize = 3;
/// xz's first bytes.
const XZ: &[u8] = b"\xfd7zXZ\x00";
/// The most memory unpacking xz may take: an attachment asking for more is refused.
const XZ_MEMORY: u64 = 64 * 1024 * 1024;

/// The setting that holds the feed's address.
pub const SETTING: &str = "MELETE_STYLED_SUBTITLES_FEED";

/// The feed's address, checked: an https URL with a host, no login in it, no fragment. Why not,
/// for a message.
///
/// # Errors
///
/// When it isn't such an address.
pub fn address(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| format!("{SETTING} isn't a URL"))?;
    if url.scheme() != "https" {
        return Err(format!("{SETTING} must start with https://"));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(format!("{SETTING} has no host"));
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(format!("{SETTING} can't hold a login or a #fragment"));
    }
    Ok(url)
}

/// A release the feed lists.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub id: u64,
    pub title: String,
}

/// A subtitle track taken out of a file of a release.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// Where it's downloaded from.
    pub url: Url,
    /// Its language as the feed gives it ("eng", "por").
    pub language: String,
    /// Its name in the file, when it has one.
    pub name: Option<String>,
}

/// A font taken out of a file of a release.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFile {
    pub url: Url,
    /// Its name in the file.
    pub name: String,
}

/// One file of a release, with what was taken out of it.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub name: String,
    pub tracks: Vec<Track>,
    pub fonts: Vec<FontFile>,
}

/// A release's files, and where its attachments may be downloaded from.
#[derive(Debug, Clone, PartialEq)]
pub struct Files {
    pub files: Vec<File>,
    /// Origins: scheme, host and port, as [`origin`] writes them.
    pub hosts: HashSet<String>,
}

/// `url`'s scheme, host and port, as places are compared.
pub fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// An answer larger than allowed.
#[derive(Debug)]
pub struct TooLarge;

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the answer is larger than allowed")
    }
}

impl std::error::Error for TooLarge {}

/// A client for the feed at one address.
pub struct Feed {
    /// For the entered address alone.
    http: crate::proxy::Http,
    /// For everywhere else its answers send it: public addresses only.
    guarded: crate::proxy::Http,
    /// Looks attachment hosts up before the proxy is asked for them.
    resolver: guard::PublicOnly,
    address: Url,
    /// Tests only: a fake on this machine, over plain http.
    local: bool,
}

impl Feed {
    /// A client for the feed at `address` (checked by [`address`]).
    ///
    /// # Errors
    ///
    /// When the address isn't https, or the HTTP client can't be made.
    pub fn new(address_set: &str) -> anyhow::Result<Feed> {
        let address = address(address_set).map_err(anyhow::Error::msg)?;
        Self::at(address, false, guard::PublicOnly::system())
    }

    /// A client for a fake on this machine, over plain http (tests only), looking names up with
    /// `lookup`.
    #[cfg(test)]
    pub fn local(base: &str, lookup: guard::Lookup) -> Feed {
        let address = Url::parse(base).unwrap();
        assert_eq!(address.host_str(), Some("127.0.0.1"));
        Self::at(address, true, guard::PublicOnly::with(lookup)).unwrap()
    }

    fn at(address: Url, local: bool, resolver: guard::PublicOnly) -> anyhow::Result<Feed> {
        let service = crate::proxy::Service::StyledSubtitles;
        let user_agent = concat!("Melete/", env!("CARGO_PKG_VERSION"));
        let http = crate::proxy::Http::new(service, move |b| {
            b.timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(user_agent)
        })?;
        let resolving = resolver.clone();
        let guarded = crate::proxy::Http::new(service, move |b| {
            b.timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(user_agent)
                .dns_resolver(resolving.clone())
        })?;
        Ok(Feed {
            http,
            guarded,
            resolver,
            address,
            local,
        })
    }

    /// Whether `url` is at the entered address's own scheme, host and port.
    fn own(&self, url: &Url) -> bool {
        origin(url) == origin(&self.address)
    }

    /// When attachments go through the proxy, which looks names up itself, `url`'s host looked
    /// up first: refused when any of its addresses is off limits. A name that changes what it
    /// points to between this and the proxy's own lookup can still get through.
    async fn vet_for_proxy(&self, url: &Url) -> anyhow::Result<()> {
        let applied = crate::proxy::current();
        if !applied.setup.uses(crate::proxy::Service::StyledSubtitles) {
            return Ok(());
        }
        // The firewall first: a name it refuses isn't looked up here either.
        let host = url.host_str().unwrap_or_default();
        let feed = crate::outgoing::Purpose::Service(crate::proxy::Service::StyledSubtitles);
        crate::firewall::check(feed, host)?;
        self.resolver.vet(host).await
    }

    /// The feed's host, as kept with what it gave.
    pub fn host(&self) -> String {
        self.address.host_str().unwrap_or_default().to_owned()
    }

    /// The releases a search for `words` finds that the feed has finished with, in its order.
    ///
    /// # Errors
    ///
    /// When the feed can't be asked, or its answer isn't a list.
    pub async fn search(&self, words: &str) -> anyhow::Result<Vec<Release>> {
        let mut url = self.address.clone();
        url.query_pairs_mut().append_pair("q", words);
        let answer: Value = self.json(url).await?;
        let list = answer
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("the feed's search answer isn't a list"))?;
        Ok(list.iter().filter_map(release).collect())
    }

    /// The files of release `id`, with their subtitle tracks and fonts.
    ///
    /// # Errors
    ///
    /// When the feed can't be asked, or its answer has no list of files.
    pub async fn files(&self, id: u64) -> anyhow::Result<Files> {
        let mut url = self.address.clone();
        url.query_pairs_mut()
            .append_pair("show", "torrent")
            .append_pair("id", &id.to_string());
        let answer: Value = self.json(url).await?;
        let files = answer
            .get("files")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("the feed's answer about a release lists no files"))?;
        let mut hosts = HashSet::from([origin(&self.address)]);
        let files = files
            .iter()
            .filter_map(|f| self.file(f, &mut hosts))
            .collect();
        Ok(Files { files, hosts })
    }

    /// One file of an answer about a release; None when it has no name.
    fn file(&self, file: &Value, hosts: &mut HashSet<String>) -> Option<File> {
        let name = file.get("filename")?.as_str()?.to_owned();
        let (mut tracks, mut fonts) = (Vec::new(), Vec::new());
        for attachment in file
            .get("attachments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(url) = attachment
                .get("url")
                .and_then(Value::as_str)
                .and_then(|u| self.resolve(u))
            else {
                continue;
            };
            let info = attachment.get("info");
            let text = |key: &str| info?.get(key)?.as_str().map(str::to_owned);
            match attachment.get("type").and_then(Value::as_str) {
                Some("subtitle") => {
                    let Some(language) = text("lang").filter(|l| (2..=8).contains(&l.len())) else {
                        continue;
                    };
                    let codec = text("codec").map(|c| c.to_ascii_lowercase());
                    let forced = info
                        .and_then(|i| i.get("forced"))
                        .is_some_and(|f| f.as_bool() == Some(true) || f.as_i64() == Some(1));
                    if forced || codec.is_some_and(|c| !crate::subtitles::is_ass(&c)) {
                        continue;
                    }
                    hosts.insert(origin(&url));
                    tracks.push(Track {
                        url,
                        language,
                        name: text("name"),
                    });
                }
                Some(_) => {
                    let Some(font) = text("name").filter(|n| is_font_name(n)) else {
                        continue;
                    };
                    hosts.insert(origin(&url));
                    fonts.push(FontFile { url, name: font });
                }
                None => {}
            }
        }
        Some(File {
            name,
            tracks,
            fonts,
        })
    }

    /// An attachment's address as the answer gives it: absolute (https, or the local fake's
    /// scheme), or a bare name taken from the entered address. None for anything else, and for
    /// an address or this machine as its host anywhere but the entered address.
    fn resolve(&self, given: &str) -> Option<Url> {
        let url = if given.contains(':') {
            Url::parse(given).ok()?
        } else {
            if given.is_empty() || given.starts_with("//") || given.contains(['\\', '?', '#']) {
                return None;
            }
            let joined = self.address.join(given).ok()?;
            (joined.host_str() == self.address.host_str()).then_some(joined)?
        };
        let allowed = self.speaks(&url) && (self.own(&url) || !guard::literal_or_local(&url));
        allowed.then_some(url)
    }

    /// Whether `url` is one this client may ask: https with a host and no login, or the local
    /// fake's.
    fn speaks(&self, url: &Url) -> bool {
        let scheme = if self.local {
            url.scheme() == self.address.scheme()
        } else {
            url.scheme() == "https"
        };
        scheme
            && url.host_str().is_some_and(|h| !h.is_empty())
            && url.username().is_empty()
            && url.password().is_none()
    }

    /// An attachment at `url`, from one of `hosts`: at most `most` bytes, unpacked when it's
    /// xz-packed (at most `most` bytes unpacked too).
    ///
    /// # Errors
    ///
    /// When it isn't on one of `hosts`, can't be fetched, or is larger than `most` (a
    /// [`TooLarge`]).
    pub async fn download(
        &self,
        url: &Url,
        hosts: &HashSet<String>,
        most: usize,
    ) -> anyhow::Result<Vec<u8>> {
        let bytes = self
            .read(url.clone(), hosts, most, DOWNLOAD_TIMEOUT)
            .await?;
        if !bytes.starts_with(XZ) {
            return Ok(bytes);
        }
        tokio::task::spawn_blocking(move || unpack(&bytes, most)).await?
    }

    async fn json(&self, url: Url) -> anyhow::Result<Value> {
        let hosts = HashSet::from([origin(&self.address)]);
        let bytes = self.read(url, &hosts, MAX_ANSWER, TIMEOUT).await?;
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("the feed's answer isn't JSON"))
    }

    /// The body at `url`, following redirects only to `hosts` (origins): at most `most` bytes.
    /// Anywhere but the entered address is asked with the client that connects only to public
    /// addresses.
    async fn read(
        &self,
        mut url: Url,
        hosts: &HashSet<String>,
        most: usize,
        timeout: Duration,
    ) -> anyhow::Result<Vec<u8>> {
        let allowed = |u: &Url| {
            self.speaks(u)
                && hosts.contains(&origin(u))
                && (self.own(u) || !guard::literal_or_local(u))
        };
        for _ in 0..=REDIRECTS {
            anyhow::ensure!(
                allowed(&url),
                "an address off the feed's own hosts was refused"
            );
            let failed =
                |err: reqwest::Error| anyhow::anyhow!("the feed: {}", crate::proxy::said(err));
            let client = if self.own(&url) {
                &self.http
            } else {
                self.vet_for_proxy(&url).await?;
                &self.guarded
            };
            let mut response = client
                .get(url.clone())
                .timeout(timeout)
                .send()
                .await
                .map_err(failed)?;
            if response.status().is_redirection() {
                let to = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| url.join(l).ok())
                    .ok_or_else(|| anyhow::anyhow!("the feed redirected nowhere"))?;
                url = to;
                continue;
            }
            anyhow::ensure!(
                response.status().is_success(),
                "the feed answered {}",
                response.status()
            );
            if response
                .content_length()
                .is_some_and(|l| l > u64::try_from(most).unwrap_or(u64::MAX))
            {
                return Err(TooLarge.into());
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(failed)? {
                if bytes.len() + chunk.len() > most {
                    return Err(TooLarge.into());
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        anyhow::bail!("the feed redirected too many times")
    }
}

/// A release in a search answer: one with a whole-number id and a title, that the feed has
/// finished with (`status` "complete"). None for anything else.
fn release(entry: &Value) -> Option<Release> {
    if entry.get("status")?.as_str()? != "complete" {
        return None;
    }
    Some(Release {
        id: entry.get("id")?.as_u64()?,
        title: entry.get("title")?.as_str()?.to_owned(),
    })
}

/// Whether a file's name is a font's.
fn is_font_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".otc", ".woff", ".woff2"]
        .iter()
        .any(|e| name.ends_with(e))
}

/// xz-packed `bytes`, unpacked: at most `most` bytes, in at most [`XZ_MEMORY`].
fn unpack(bytes: &[u8], most: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
    let stream = liblzma::stream::Stream::new_stream_decoder(XZ_MEMORY, 0)
        .map_err(|_| anyhow::anyhow!("an attachment couldn't be unpacked"))?;
    liblzma::read::XzDecoder::new_stream(bytes, stream)
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|_| anyhow::anyhow!("an attachment couldn't be unpacked"))?;
    if out.len() > most {
        return Err(TooLarge.into());
    }
    Ok(out)
}

pub mod guard;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
