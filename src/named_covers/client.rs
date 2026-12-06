//! Deezer's and Apple's iTunes search, asked for an album's cover by its artist and title. Each
//! is asked one search with those two and nothing else, and a result is used only when its
//! artist and title are the album's, compared as titles are ([`crate::search::comparable`]).
//! The cover is fetched from the service's own image server (Deezer's `*.dzcdn.net`, Apple's
//! `*.mzstatic.com`) over https: an address anywhere else is refused, and so are redirects
//! anywhere but the service's own hosts. Requests have a timeout, answers a size cap, and only
//! a JPEG, PNG or WebP is kept.

use std::time::Duration;

use serde::Deserialize;

const DEEZER: &str = "https://api.deezer.com";
const ITUNES: &str = "https://itunes.apple.com";
/// The largest search answer read; 25 albums are a few kilobytes.
const MAX_ANSWER: usize = 1024 * 1024;
/// The largest cover read.
pub const MAX_COVER: usize = 10 * 1024 * 1024;
/// How long a request may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The service a cover came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Deezer,
    Itunes,
}

impl Source {
    /// Its name in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Deezer => "deezer",
            Source::Itunes => "itunes",
        }
    }

    /// Whether `url` is on its image server, over https.
    pub fn serves_images(self, url: &reqwest::Url) -> bool {
        let host = url.host_str().unwrap_or_default();
        let domain = match self {
            Source::Deezer => ".dzcdn.net",
            Source::Itunes => ".mzstatic.com",
        };
        url.scheme() == "https" && host.ends_with(domain) && url.port().is_none()
    }

    /// Whether `url` is one of its hosts (its API or its image server), over https: where a
    /// redirect may go.
    fn owns(self, url: &reqwest::Url) -> bool {
        let api = match self {
            Source::Deezer => "api.deezer.com",
            Source::Itunes => "itunes.apple.com",
        };
        self.serves_images(url) || (url.scheme() == "https" && url.host_str() == Some(api))
    }
}

/// A cover found by name: the service it came from and its bytes.
#[derive(Debug, PartialEq)]
pub struct Cover {
    pub source: Source,
    pub bytes: Vec<u8>,
}

/// Where the client asks: the real services, or tests' fakes.
#[derive(Clone)]
struct Bases {
    deezer: String,
    itunes: String,
    /// Tests only: where an image address that passed the checks is fetched from instead, its
    /// path kept.
    images: Option<String>,
}

/// A client for both services.
pub struct Client {
    deezer: crate::proxy::Http,
    itunes: crate::proxy::Http,
    bases: Bases,
}

#[derive(Deserialize)]
struct DeezerAnswer {
    #[serde(default)]
    data: Vec<DeezerAlbum>,
    /// Deezer answers 200 with an error (a quota, a bad query) in place of results.
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct DeezerAlbum {
    #[serde(default)]
    title: String,
    artist: Option<DeezerArtist>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
}

#[derive(Deserialize)]
struct DeezerArtist {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct ItunesAnswer {
    #[serde(default)]
    results: Vec<ItunesAlbum>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesAlbum {
    #[serde(default)]
    collection_name: String,
    #[serde(default)]
    artist_name: String,
    artwork_url100: Option<String>,
}

/// Whether two names are the same as titles are compared: case, accents, punctuation, spaces
/// and a leading article aside. Names that are only punctuation are compared as they are,
/// case aside, so "!!!" isn't taken for "???".
pub fn same_name(a: &str, b: &str) -> bool {
    let (ca, cb) = (crate::search::comparable(a), crate::search::comparable(b));
    if ca.is_empty() || cb.is_empty() {
        let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
        return !a.is_empty() && a == b;
    }
    ca == cb
}

/// Apple's 100-pixel artwork address at 1000 pixels: its last part's `100x100bb` size as
/// `1000x1000bb`.
fn itunes_large(url: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, last)) if last.contains("100x100bb") => {
            format!("{head}/{}", last.replacen("100x100bb", "1000x1000bb", 1))
        }
        _ => url.to_owned(),
    }
}

/// An artist's name without a nickname in quotes, as the services list artists: `Alice "Ace"
/// Smith` as `Alice Smith`. The name as it is when it has no nickname, a quote left
/// open, or nothing outside the quotes.
pub fn without_nickname(name: &str) -> String {
    let quote = |c: char| matches!(c, '"' | '\u{201c}' | '\u{201d}');
    let mut outside = String::new();
    let (mut open, mut quotes) = (false, 0);
    for c in name.chars() {
        if quote(c) {
            open = !open;
            quotes += 1;
        } else if !open {
            outside.push(c);
        }
    }
    let outside = outside.split_whitespace().collect::<Vec<_>>().join(" ");
    if quotes == 0 || open || outside.is_empty() {
        return name.to_owned();
    }
    outside
}

/// Whether a service's artist is the album's: the same name, or the same once a nickname in
/// quotes is left out of both.
fn same_artist(theirs: &str, ours: &str) -> bool {
    same_name(theirs, ours) || same_name(&without_nickname(theirs), &without_nickname(ours))
}

/// A name as it goes in Deezer's quoted query: without quotes of its own.
fn quoted(name: &str) -> String {
    name.replace('"', " ").trim().to_owned()
}

/// Whether `bytes` are a JPEG, PNG or WebP, by their first bytes.
pub fn is_cover(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

impl Client {
    /// A client for api.deezer.com and itunes.apple.com.
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP clients can't be built.
    pub fn new() -> anyhow::Result<Self> {
        Self::with_bases(DEEZER.into(), ITUNES.into(), None)
    }

    /// A client for other addresses (tests' fakes); with `images`, image addresses that pass
    /// the checks are fetched from there, their path kept.
    pub fn with_bases(
        deezer: String,
        itunes: String,
        images: Option<String>,
    ) -> anyhow::Result<Self> {
        let http = |service, source: Source| {
            crate::proxy::Http::new(service, move |b| {
                b.timeout(TIMEOUT)
                    .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                        if attempt.previous().len() >= 3 {
                            attempt.error("too many redirects")
                        } else if source.owns(attempt.url()) {
                            attempt.follow()
                        } else {
                            attempt.error("redirected off the service's own hosts")
                        }
                    }))
                    .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
            })
        };
        Ok(Self {
            deezer: http(crate::proxy::Service::Deezer, Source::Deezer)?,
            itunes: http(crate::proxy::Service::Itunes, Source::Itunes)?,
            bases: Bases {
                deezer,
                itunes,
                images,
            },
        })
    }

    /// The cover of `artist`'s album `title`: Deezer's, else Apple's. None when neither has a
    /// result that's the same album with a cover it serves.
    ///
    /// # Errors
    ///
    /// When either service can't be asked, or answers with an error: then nothing is known.
    pub async fn find(&self, artist: &str, title: &str) -> anyhow::Result<Option<Cover>> {
        for source in [Source::Deezer, Source::Itunes] {
            let Some(url) = self.search(source, artist, title).await? else {
                continue;
            };
            if let Some(bytes) = self.image(source, &url).await? {
                return Ok(Some(Cover { source, bytes }));
            }
        }
        Ok(None)
    }

    /// The cover address of the first result of `source`'s search that is `artist`'s `title`.
    async fn search(
        &self,
        source: Source,
        artist: &str,
        title: &str,
    ) -> anyhow::Result<Option<String>> {
        let named = |a: &str, t: &str| same_artist(a, artist) && same_name(t, title);
        // Asked without a nickname in quotes, as the services list artists.
        let artist = without_nickname(artist);
        match source {
            Source::Deezer => {
                let query = format!("artist:\"{}\" album:\"{}\"", quoted(&artist), quoted(title));
                let url = reqwest::Url::parse_with_params(
                    &format!("{}/search/album", self.bases.deezer),
                    &[("q", query)],
                )?;
                let answer: DeezerAnswer = self.json(source, url).await?;
                anyhow::ensure!(answer.error.is_none(), "Deezer answered with an error");
                Ok(answer
                    .data
                    .into_iter()
                    .filter(|a| named(a.artist.as_ref().map_or("", |r| &r.name), &a.title))
                    .find_map(|a| a.cover_xl.or(a.cover_big)))
            }
            Source::Itunes => {
                let url = reqwest::Url::parse_with_params(
                    &format!("{}/search", self.bases.itunes),
                    &[
                        ("term", format!("{artist} {title}").as_str()),
                        ("entity", "album"),
                        ("limit", "25"),
                    ],
                )?;
                let answer: ItunesAnswer = self.json(source, url).await?;
                Ok(answer
                    .results
                    .into_iter()
                    .filter(|a| named(&a.artist_name, &a.collection_name))
                    .find_map(|a| a.artwork_url100.as_deref().map(itunes_large)))
            }
        }
    }

    fn http(&self, source: Source) -> &crate::proxy::Http {
        match source {
            Source::Deezer => &self.deezer,
            Source::Itunes => &self.itunes,
        }
    }

    async fn json<T: serde::de::DeserializeOwned>(
        &self,
        source: Source,
        url: reqwest::Url,
    ) -> anyhow::Result<T> {
        let bytes = self.read(source, url, MAX_ANSWER).await?;
        serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("{}'s search answer couldn't be read", source.as_str()))
    }

    /// The cover at `url`, when it's on `source`'s image server and is a JPEG, PNG or WebP of
    /// at most [`MAX_COVER`]; None (refused) otherwise.
    async fn image(&self, source: Source, url: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let Ok(url) = reqwest::Url::parse(url) else {
            return Ok(None);
        };
        if !source.serves_images(&url) {
            tracing::warn!(
                source = source.as_str(),
                "refused a cover address off the service's image server"
            );
            return Ok(None);
        }
        let url = match &self.bases.images {
            Some(base) => reqwest::Url::parse(&format!("{base}{}", url.path()))?,
            None => url,
        };
        match self.read(source, url, MAX_COVER).await {
            Ok(bytes) if is_cover(&bytes) => Ok(Some(bytes)),
            Ok(_) => Ok(None),
            Err(err) if err.is::<TooLarge>() => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The body at `url`, at most `most` bytes.
    async fn read(
        &self,
        source: Source,
        url: reqwest::Url,
        most: usize,
    ) -> anyhow::Result<Vec<u8>> {
        let who = source.as_str();
        let failed = |err: reqwest::Error| anyhow::anyhow!("{who}: {}", err.without_url());
        let mut response = self.http(source).get(url).send().await.map_err(failed)?;
        anyhow::ensure!(
            response.status().is_success(),
            "{who} answered {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if bytes.len() + chunk.len() > most {
                return Err(TooLarge.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

/// An answer larger than allowed.
#[derive(Debug)]
struct TooLarge;

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the answer is too large")
    }
}

impl std::error::Error for TooLarge {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_covers_only_from_each_services_image_server_over_https() {
        let ok = |s: Source, u: &str| s.serves_images(&reqwest::Url::parse(u).unwrap());
        assert!(ok(
            Source::Deezer,
            "https://cdn-images.dzcdn.net/images/cover/x/1000x1000.jpg"
        ));
        assert!(ok(Source::Deezer, "https://e-cdns-images.dzcdn.net/x.jpg"));
        assert!(!ok(Source::Deezer, "http://cdn-images.dzcdn.net/x.jpg"));
        assert!(!ok(Source::Deezer, "https://dzcdn.net.evil.example/x.jpg"));
        assert!(!ok(Source::Deezer, "https://evil-dzcdn.net/x.jpg"));
        assert!(!ok(Source::Deezer, "https://is1-ssl.mzstatic.com/x.jpg"));
        assert!(!ok(
            Source::Deezer,
            "https://cdn-images.dzcdn.net:8443/x.jpg"
        ));
        assert!(ok(
            Source::Itunes,
            "https://is1-ssl.mzstatic.com/image/thumb/x/1000x1000bb.jpg"
        ));
        assert!(!ok(Source::Itunes, "https://itunes.apple.com/x.jpg"));
        assert!(!ok(
            Source::Itunes,
            "https://mzstatic.com.evil.example/x.jpg"
        ));
        let owns = |s: Source, u: &str| s.owns(&reqwest::Url::parse(u).unwrap());
        assert!(owns(Source::Deezer, "https://api.deezer.com/search/album"));
        assert!(!owns(Source::Deezer, "http://api.deezer.com/search/album"));
        assert!(owns(Source::Itunes, "https://itunes.apple.com/search"));
        assert!(!owns(Source::Itunes, "https://api.deezer.com/search"));
    }

    #[test]
    fn names_are_the_same_only_apart_from_case_accents_punctuation_and_the() {
        assert!(same_name("The Beatles", "beatles"));
        assert!(same_name("Björk", "BJORK"));
        assert!(same_name("Mixtape  Vol. 1", "mixtape vol 1"));
        assert!(same_name("AC/DC", "AC DC"));
        assert!(!same_name("Mixtape Vol. 1", "Mixtape Vol. 1 (Deluxe)"));
        assert!(!same_name("Mixtape", "Mixtapes"));
        assert!(same_name("!!!", "!!!"));
        assert!(!same_name("!!!", "???"));
        assert!(!same_name("", ""));
    }

    #[test]
    fn an_artists_nickname_in_quotes_is_left_out() {
        assert_eq!(without_nickname(r#"Alice "Ace" Smith"#), "Alice Smith");
        assert_eq!(
            without_nickname("Alice \u{201c}Ace\u{201d} Smith"),
            "Alice Smith"
        );
        assert_eq!(without_nickname("Carol Jones"), "Carol Jones");
        assert_eq!(without_nickname(r#""Weird Al""#), r#""Weird Al""#);
        assert_eq!(without_nickname(r#"Open "quote"#), r#"Open "quote"#);
        assert!(same_artist("Alice Smith", r#"Alice "Ace" Smith"#));
        assert!(same_artist(r#"Alice "Ace" Smith"#, "Alice Smith"));
        assert!(!same_artist("Bob Smith", r#"Alice "Ace" Smith"#));
    }

    #[test]
    fn asks_apple_for_its_artwork_at_1000_pixels() {
        assert_eq!(
            itunes_large("https://is1-ssl.mzstatic.com/image/thumb/Music/a/b/100x100bb.jpg"),
            "https://is1-ssl.mzstatic.com/image/thumb/Music/a/b/1000x1000bb.jpg"
        );
        assert_eq!(
            itunes_large("https://is1-ssl.mzstatic.com/image/x/60x60bb.jpg"),
            "https://is1-ssl.mzstatic.com/image/x/60x60bb.jpg"
        );
    }

    #[test]
    fn keeps_only_jpeg_png_and_webp() {
        assert!(is_cover(b"\xff\xd8\xff\xe0jpeg"));
        assert!(is_cover(b"\x89PNG\r\n\x1a\nrest"));
        assert!(is_cover(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_cover(b"GIF89a"));
        assert!(!is_cover(b"<html>"));
    }
}
