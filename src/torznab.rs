//! Torznab: asking torrent indexers (Prowlarr's per-indexer feeds) what they have. The only
//! code that talks to indexers.
//!
//! Torznab puts the API key in the query string, and download links carry it too. So errors
//! never quote URLs (reqwest's are stripped of theirs), redirects aren't followed, and download
//! links stay inside Melete: `Item`'s Debug output hides them, and nothing returns them to API
//! clients. Guids and info URLs are treated the same way: feeds behind Prowlarr often use the
//! tracker's download link, passkey included, as the guid.

use std::fmt;
use std::time::Duration;

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use reqwest::StatusCode;

mod other_kinds;
mod page;
mod resting;
mod solver;
mod xml;

pub use other_kinds::*;
pub use solver::{has_flaresolverr, use_flaresolverr};
pub use xml::*;

/// The largest reply read; a page of 100 results is well under 1 MiB.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Why an indexer gave no results. The messages never quote a URL, so never the API key.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The indexer refused the API key.
    Rejected,
    /// Prowlarr has the indexer turned off.
    Disabled,
    /// No answer: the connection failed or timed out, the URL isn't one, or the indexer needs
    /// FlareSolverr and none is set. The reason never holds the URL.
    Unreachable(String),
    /// An HTTP status other than success, 401, 403, 410 or 429.
    Status(u16),
    /// HTTP 429: the indexer wants fewer requests, and isn't asked again for `wait`.
    Limited {
        /// How long it's left alone ([`resting`]).
        wait: Duration,
    },
    /// Not asked: it answered 429 a short while ago, and its rest has `left` to run.
    Resting {
        /// What's left of the rest.
        left: Duration,
    },
    /// A 401 or 403 that doesn't say the key is wrong: the site refused the request for its
    /// own reasons (it wants a key, or checks for a browser first).
    Refused {
        /// The HTTP status, 401 or 403.
        status: u16,
        /// Whether the request carried an API key.
        key_sent: bool,
    },
    /// The indexer answered with a Torznab error.
    Indexer {
        /// Torznab's error code, as sent.
        code: String,
        /// The indexer's own words, cut to 200 characters.
        description: String,
    },
    /// The reply was over the size cap (16 MiB).
    TooLarge,
    /// The reply wasn't what the indexer's kind sends (not Torznab, not UTF-8, no results
    /// table).
    Malformed(String),
    /// A web page came back where a feed should be, saying this (its heading, else its title),
    /// as a site that has turned its feed off answers.
    WebPage(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Rejected => f.write_str("the indexer rejected the API key"),
            Error::Disabled => f.write_str("the indexer is turned off in Prowlarr"),
            Error::Unreachable(reason) => write!(f, "can't reach the indexer: {reason}"),
            Error::Status(status) => write!(f, "the indexer answered {status}"),
            Error::Limited { wait } => resting::say_limited(f, *wait),
            Error::Resting { left } => resting::say_resting(f, *left),
            Error::Refused {
                status,
                key_sent: true,
            } => write!(
                f,
                "the indexer refused the request (HTTP {status}) without saying the API key is wrong; the site may check for a browser before its feed"
            ),
            Error::Refused {
                status,
                key_sent: false,
            } => write!(
                f,
                "the indexer refused the request (HTTP {status}); it may want an API key, or check for a browser before its feed"
            ),
            Error::Indexer { code, description } => {
                write!(f, "the indexer reported error {code}: {description}")
            }
            Error::TooLarge => write!(
                f,
                "the indexer sent more than {} MiB",
                MAX_RESPONSE_BYTES >> 20
            ),
            Error::Malformed(reason) => write!(f, "the indexer's reply couldn't be read: {reason}"),
            Error::WebPage(said) => {
                write!(f, "the indexer answered a web page, not a feed: {said}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Where an indexer is and its key.
pub struct Endpoint<'a> {
    /// The feed's URL (for Prowlarr, one indexer's Torznab URL), without the key.
    pub url: &'a str,
    /// The indexer's API key. Only Torznab feeds are sent it, in the query string, and only
    /// when it isn't empty.
    pub api_key: &'a str,
}

/// What an indexer says it can do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// Standard category ids (Prowlarr adds its own, from 100000; those are left out).
    pub categories: Vec<i64>,
    /// The parameters movie and TV searches take; empty when unavailable.
    pub movie_search: Vec<String>,
    /// The same for TV searches.
    pub tv_search: Vec<String>,
}

/// One release an indexer listed. Its Debug output hides the guid and both links.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Item {
    /// The release name, as the indexer gives it.
    pub title: String,
    /// May carry a tracker passkey (some feeds use the download link): never logged or returned.
    pub guid: Option<String>,
    /// The torrent or magnet link. It carries the API key: never logged or returned.
    pub download_url: Option<String>,
    /// The release's page on the tracker. Treated like the guid.
    pub info_url: Option<String>,
    /// Unix seconds.
    pub published: Option<i64>,
    /// The download's size in bytes.
    pub size: Option<u64>,
    /// Peers with the whole release.
    pub seeders: Option<u32>,
    /// The indexer's peer count: Torznab's `peers`, or the leechers where an indexer lists
    /// them apart from the seeders.
    pub peers: Option<u32>,
    /// Torznab category ids (2000 movies, 5000 TV and so on); empty when the feed gives none.
    pub categories: Vec<i64>,
    /// The torrent's info hash, as the feed writes it.
    pub infohash: Option<String>,
    /// As custom formats name indexer flags: "freeleech", "halfleech", "double_upload"…
    pub flags: Vec<String>,
    /// The title's ids, when the indexer gives them; the IMDb id without its "tt".
    pub imdb_id: Option<String>,
    /// The TVDB id.
    pub tvdb_id: Option<i64>,
    /// The TMDB id.
    pub tmdb_id: Option<i64>,
}

impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Item")
            .field("title", &self.title)
            .field("guid", &self.guid.as_ref().map(|_| "(hidden)"))
            .field(
                "download_url",
                &self.download_url.as_ref().map(|_| "(hidden)"),
            )
            .field("info_url", &self.info_url.as_ref().map(|_| "(hidden)"))
            .field("published", &self.published)
            .field("size", &self.size)
            .field("seeders", &self.seeders)
            .field("peers", &self.peers)
            .field("categories", &self.categories)
            .field("infohash", &self.infohash)
            .field("flags", &self.flags)
            .field("imdb_id", &self.imdb_id)
            .field("tvdb_id", &self.tvdb_id)
            .field("tmdb_id", &self.tmdb_id)
            .finish()
    }
}

/// Asks indexers for results. Holds the HTTP clients every indexer request goes through, one
/// direct and one through the proxy, each indexer using the one it's set to ([`Client::through`]):
/// 30-second timeout, no redirects, a User-Agent that names only Melete and its version.
#[derive(Clone)]
pub struct Client {
    direct: crate::proxy::Http,
    proxied: crate::proxy::Http,
    through: bool,
}

impl Client {
    /// A client with that HTTP setup, direct until [`Client::through`] says otherwise.
    ///
    /// # Errors
    ///
    /// When the HTTP client can't be built (no TLS backend).
    pub fn new() -> anyhow::Result<Self> {
        let build = |through| {
            crate::proxy::Http::through(crate::outgoing::Purpose::Indexers, through, |b| {
                b.timeout(Duration::from_secs(30))
                    // The key is in the URL; a redirect would hand it to wherever it points.
                    .redirect(reqwest::redirect::Policy::none())
                    .user_agent(concat!("melete/", env!("CARGO_PKG_VERSION")))
            })
        };
        let (direct, proxied) = (build(false)?, build(true)?);
        Ok(Self {
            direct,
            proxied,
            through: false,
        })
    }

    /// The client for an indexer set to go through the proxy (`proxy`), or direct.
    pub fn through(&self, proxy: bool) -> Self {
        Self {
            through: proxy,
            ..self.clone()
        }
    }

    /// Asks a Torznab indexer what it can do (`t=caps`).
    pub async fn caps(&self, endpoint: &Endpoint<'_>) -> Result<Caps, Error> {
        parse_caps(&self.get(endpoint, &[("t", "caps")]).await?)
    }

    /// [`Client::search_as`], without the rest ([`resting`]).
    async fn search_kind(
        &self,
        kind: Kind,
        endpoint: &Endpoint<'_>,
        params: &[(&str, &str)],
    ) -> Result<Vec<Item>, Error> {
        let param = |name: &str| params.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
        let wanted: Vec<i64> = param("cat")
            .unwrap_or_default()
            .split(',')
            .filter_map(|c| c.parse().ok())
            .collect();
        match kind {
            Kind::Torznab => self.search(endpoint, params).await,
            Kind::Apibay => {
                let base = endpoint.url.trim_end_matches('/');
                let query = param("imdbid")
                    .map(|id| format!("tt{id}"))
                    .or(param("q").map(str::to_owned));
                let mut items = Vec::new();
                match query {
                    Some(q) => {
                        let (category, known) = apibay_categories(&wanted);
                        let json = self
                            .fetch(&format!("{base}/q.php"), &[("q", &q), ("cat", category)])
                            .await?;
                        items.extend(parse_apibay_in(&json, known)?);
                    }
                    // Newest: the last two days' busiest of each video category asked for.
                    None => {
                        for (category, kind) in APIBAY_CATEGORIES {
                            if !wanted.iter().any(|w| w / 1000 == kind / 1000) {
                                continue;
                            }
                            let url = format!("{base}/precompiled/data_top100_48h_{category}.json");
                            items.extend(parse_apibay(&self.fetch(&url, &[]).await?)?);
                        }
                        let mut seen = std::collections::HashSet::new();
                        items.retain(|i: &Item| seen.insert(i.infohash.clone()));
                    }
                }
                items.retain(|i| {
                    i.categories
                        .iter()
                        .any(|c| wanted.iter().any(|w| w / 1000 == c / 1000))
                });
                Ok(items)
            }
            Kind::Uindex => {
                let Some(flaresolverr) = self.solver() else {
                    return Err(Error::Unreachable(
                        "Uindex sits behind Cloudflare's check; set MELETE_FLARESOLVERR_URL".into(),
                    ));
                };
                search_uindex(&flaresolverr, endpoint.url, param("q"), &wanted).await
            }
            Kind::Nyaa => {
                // Without its season and episode, which fansubs write as "- 05"; a series' number
                // from the first episode stays.
                let films = wanted.iter().any(|w| w / 1000 == 2);
                // Manga in its English-translated Literature, when comics are all that's asked for.
                let manga = !wanted.is_empty() && wanted.iter().all(|w| *w == 7030);
                let title = param("q").map(|q| {
                    if manga {
                        q.to_owned()
                    } else {
                        nyaa_words(q, films).to_owned()
                    }
                });
                let category = if manga { "3_1" } else { "1_2" };
                let mut query = vec![("page", "rss"), ("c", category), ("f", "0")];
                if let Some(title) = title.as_deref() {
                    query.push(("q", title));
                }
                let xml = self
                    .fetch(endpoint.url.trim_end_matches('/'), &query)
                    .await?;
                let mut items = parse_items(&xml)?;
                // English-translated anime (series, and its films), or manga.
                for item in &mut items {
                    item.categories = if manga { vec![7030] } else { vec![5070, 2000] };
                }
                Ok(items)
            }
        }
    }

    /// Runs a search: `params` are Torznab's ("t", "q", "cat", "imdbid", "season"…). With only
    /// `t=search`, indexers list their newest releases.
    pub async fn search(
        &self,
        endpoint: &Endpoint<'_>,
        params: &[(&str, &str)],
    ) -> Result<Vec<Item>, Error> {
        parse_items(&self.get(endpoint, params).await?)
    }

    async fn get(&self, endpoint: &Endpoint<'_>, params: &[(&str, &str)]) -> Result<String, Error> {
        let mut query = params.to_vec();
        // A feed without a key is sent none: some read an empty `apikey` as a wrong one.
        let key = endpoint.api_key.trim();
        if !key.is_empty() {
            query.push(("apikey", key));
        }
        match self
            .fetch_keyed(endpoint.url, &query, !key.is_empty())
            .await
        {
            // A feed with no key that turns Melete away may want a browser first, as
            // AnimeTosho's does: asked again through FlareSolverr when one is set. A feed with
            // a key never is, so no key reaches the browser.
            Err(
                refused @ Error::Refused {
                    key_sent: false, ..
                },
            ) => match self.solver() {
                Some(flaresolverr) => feed_through(&flaresolverr, endpoint.url, &query).await,
                None => Err(refused),
            },
            answer => answer,
        }
    }

    /// GETs a URL with a query, as text: the timeout, the size cap, no redirects, and errors
    /// without the URL hold for every kind of indexer.
    async fn fetch(&self, url: &str, params: &[(&str, &str)]) -> Result<String, Error> {
        self.fetch_keyed(url, params, false).await
    }

    /// [`Client::fetch`], `key_sent` saying whether the query carries an API key.
    async fn fetch_keyed(
        &self,
        url: &str,
        params: &[(&str, &str)],
        key_sent: bool,
    ) -> Result<String, Error> {
        let unreachable = |err: reqwest::Error| Error::Unreachable(crate::proxy::said(err));
        let http = if self.through {
            &self.proxied
        } else {
            &self.direct
        };
        let mut response = http
            .get(url)
            .query(params)
            .send()
            .await
            .map_err(unreachable)?;
        match response.status() {
            status @ (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                let body = read_body(&mut response).await.unwrap_or_default();
                return Err(refused(status, &body, key_sent));
            }
            StatusCode::GONE => return Err(Error::Disabled),
            StatusCode::TOO_MANY_REQUESTS => {
                let after = response.headers().get(reqwest::header::RETRY_AFTER);
                let wait = resting::wait(after.and_then(|v| v.to_str().ok()));
                return Err(Error::Limited { wait });
            }
            status if !status.is_success() => return Err(Error::Status(status.as_u16())),
            _ => {}
        }
        read_body(&mut response).await
    }
}

/// A feed fetched by FlareSolverr's browser, as the feed's own text.
async fn feed_through(
    flaresolverr: &crate::flaresolverr::Client,
    url: &str,
    query: &[(&str, &str)],
) -> Result<String, Error> {
    let url = reqwest::Url::parse_with_params(url, query)
        .map_err(|_| Error::Unreachable("the indexer's address isn't one".into()))?;
    let page = flaresolverr
        .get(url.as_str())
        .await
        .map_err(|why| Error::Unreachable(format!("refused, and through {why}")))?;
    Ok(feed_in(&page))
}

/// The feed in the page a browser shows for it. Chrome shows XML as text, escaped inside a
/// `<pre>`; a browser that keeps the XML as it is leaves nothing to undo.
fn feed_in(page: &str) -> String {
    let inner = page.find("<pre").and_then(|start| {
        let open = start + page[start..].find('>')? + 1;
        let close = page.rfind("</pre>")?;
        (open <= close).then(|| &page[open..close])
    });
    match inner {
        Some(text) if text.contains("&lt;") => text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&apos;", "'")
            // Last, so an escaped "&amp;" in the feed stays one.
            .replace("&amp;", "&"),
        _ => page.to_owned(),
    }
}

/// Why an indexer answered 401 or 403. A Torznab error in the reply says (code 100: the key);
/// without one, a 401 to a request with a key turns the key down, and anything else is the
/// site refusing the request for its own reasons.
fn refused(status: StatusCode, body: &str, key_sent: bool) -> Error {
    match parse_items(body) {
        Err(said @ (Error::Rejected | Error::Indexer { .. })) => said,
        _ if status == StatusCode::UNAUTHORIZED && key_sent => Error::Rejected,
        _ => Error::Refused {
            status: status.as_u16(),
            key_sent,
        },
    }
}

/// A reply's body as text, up to the size cap.
async fn read_body(response: &mut reqwest::Response) -> Result<String, Error> {
    let unreachable = |err: reqwest::Error| Error::Unreachable(crate::proxy::said(err));
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(Error::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    // A letter in another encoding costs its own name a letter, not the reply.
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// How an indexer is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A Torznab feed, Prowlarr's or any other.
    Torznab,
    /// The Pirate Bay's JSON API (apibay.org).
    Apibay,
    /// Nyaa's RSS feed.
    Nyaa,
    /// Uindex's search page, through FlareSolverr (it's behind Cloudflare's check).
    Uindex,
}

impl Kind {
    /// The kind stored as `kind` ("torznab", "apibay", "nyaa" or "uindex"); `None` for any
    /// other text.
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "torznab" => Some(Kind::Torznab),
            "apibay" => Some(Kind::Apibay),
            "nyaa" => Some(Kind::Nyaa),
            "uindex" => Some(Kind::Uindex),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn reads_prowlarrs_caps() {
        let caps = parse_caps(include_str!("../tests/fixtures/prowlarr/caps.xml")).unwrap();
        assert_eq!(caps.categories, [2000, 2040, 2045, 5000, 5040]);
        assert_eq!(caps.movie_search, ["q", "imdbid", "tmdbid"]);
        assert_eq!(caps.tv_search, ["q", "season", "ep", "tvdbid"]);
    }

    #[test]
    fn reads_prowlarrs_results() {
        let items = parse_items(include_str!("../tests/fixtures/prowlarr/search.xml")).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            item.title,
            "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR"
        );
        assert_eq!(item.guid.as_deref(), Some("https://fake.example/t/1"));
        let link = item.download_url.as_deref().unwrap();
        assert!(
            link.starts_with("http://127.0.0.1:19696/1/download?apikey=KEY&link="),
            "{link}"
        );
        assert_eq!(item.info_url.as_deref(), Some("https://fake.example/t/1"));
        assert_eq!(item.published, Some(1_792_836_000));
        assert_eq!(
            (item.size, item.seeders, item.peers),
            (Some(78_000_000_000), Some(120), Some(150))
        );
        assert_eq!(item.categories, [2045]);
        assert_eq!(
            item.infohash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(item.flags, ["freeleech"]);
        let debug = format!("{item:?}");
        assert!(
            !debug.contains("apikey") && !debug.contains("fake.example"),
            "Debug hides links: {debug}"
        );
    }

    #[test]
    fn reads_the_ids_an_indexer_gives() {
        let xml = r#"<rss><channel>
            <item><title>a</title><torznab:attr name="imdbid" value="0111161"/>
              <torznab:attr name="tvdbid" value="81189"/><torznab:attr name="tmdbid" value="278"/></item>
            <item><title>b</title><torznab:attr name="imdb" value="tt15239678"/>
              <torznab:attr name="tvdbid" value="0"/><torznab:attr name="imdbid" value="0000000"/></item>
            </channel></rss>"#;
        let items = parse_items(xml).unwrap();
        let ids = |i: &Item| (i.imdb_id.clone(), i.tvdb_id, i.tmdb_id);
        assert_eq!(
            ids(&items[0]),
            (Some("111161".into()), Some(81189), Some(278))
        );
        assert_eq!(
            ids(&items[1]),
            (Some("15239678".into()), None, None),
            "0 is unknown"
        );
    }

    #[test]
    fn a_title_escaped_twice_is_read_once_more_and_nothing_else_is() {
        let title = |written: &str| {
            let xml = format!(
                "<rss><channel><item><title>{written}</title><guid>a&amp;amp;b</guid>\
                 <link>https://tracker.example/?a=1&amp;amp;b=2</link></item></channel></rss>"
            );
            let item = parse_items(&xml).unwrap().remove(0);
            assert_eq!(item.guid.as_deref(), Some("a&amp;b"));
            assert_eq!(
                item.download_url.as_deref(),
                Some("https://tracker.example/?a=1&amp;b=2")
            );
            item.title
        };
        for (written, read) in [
            ("Tom &amp;amp; Jerry", "Tom & Jerry"),
            ("Tom &amp; Jerry", "Tom & Jerry"),
            ("<![CDATA[Tom &amp; Jerry]]>", "Tom & Jerry"),
            ("Charlotte&amp;#39;s Web", "Charlotte's Web"),
            ("Charlotte&amp;#x27;s Web", "Charlotte's Web"),
            (
                "&amp;quot;A&amp;quot; &amp;lt;B&amp;gt; &amp;apos;C&amp;apos;",
                "\"A\" <B> 'C'",
            ),
            // Once only: what a name says after that is its own.
            ("A &amp;amp;amp; B", "A &amp; B"),
            // Not entities, unknown ones, and characters no title has stay as written.
            ("Q&amp;A; Live", "Q&A; Live"),
            ("Rock &amp; Roll &amp;", "Rock & Roll &"),
            ("A &amp;nbsp; B", "A &nbsp; B"),
            (
                "A &amp;#0; &amp;#10; &amp;#x110000; B",
                "A &#0; &#10; &#x110000; B",
            ),
            ("葬送 &amp;amp; フリーレン &amp;", "葬送 & フリーレン &"),
        ] {
            assert_eq!(title(written), read, "{written}");
        }
    }

    #[test]
    fn reads_entities_cdata_and_errors() {
        let xml = r#"<rss><channel><item><title><![CDATA[A & B]]> &amp; C&#33;</title>
            <link>magnet:?xt=urn:btih:ab&amp;dn=x</link></item><item><title></title></item></channel></rss>"#;
        let items = parse_items(xml).unwrap();
        assert_eq!(items.len(), 1, "items without a title are dropped");
        assert_eq!(items[0].title, "A & B & C!");
        assert_eq!(
            items[0].download_url.as_deref(),
            Some("magnet:?xt=urn:btih:ab&dn=x")
        );
        let error =
            r#"<?xml version="1.0"?><error code="410" description="Indexer is disabled" />"#;
        assert_eq!(
            parse_items(error).unwrap_err(),
            Error::Indexer {
                code: "410".into(),
                description: "Indexer is disabled".into()
            }
        );
        assert_eq!(
            parse_caps(r#"<error code="100" description="Invalid API Key"/>"#).unwrap_err(),
            Error::Rejected
        );
        assert!(matches!(
            parse_items("<html>login</html>").unwrap_err(),
            Error::Malformed(_)
        ));
        assert!(matches!(
            parse_items("<rss><item><title>x</rss>").unwrap_err(),
            Error::Malformed(_)
        ));
        // A reply cut off inside an item isn't a shorter list.
        let cut = "<rss><channel><item><title>a</title></item><item><title>b</title>";
        assert!(matches!(parse_items(cut).unwrap_err(), Error::Malformed(_)));
        // Enclosures and attributes written with end tags count too.
        let long = r#"<rss><channel><item><title>a</title>
            <enclosure url="https://x/1.torrent" length="5"></enclosure>
            <torznab:attr name="seeders" value="7"></torznab:attr></item></channel></rss>"#;
        let item = &parse_items(long).unwrap()[0];
        assert_eq!(
            (item.download_url.as_deref(), item.size, item.seeders),
            (Some("https://x/1.torrent"), Some(5), Some(7))
        );
        // Error descriptions are cut short.
        let wordy = format!(
            r#"<error code="900" description="{}"/>"#,
            "x".repeat(10_000)
        );
        match parse_items(&wordy).unwrap_err() {
            Error::Indexer { description, .. } => assert_eq!(description.len(), 200),
            other => panic!("{other:?}"),
        }
    }

    /// One name written badly costs that name a letter, not every result with it.
    #[tokio::test]
    async fn a_badly_written_name_doesnt_lose_the_others() {
        let xml = "<rss><channel><item><title>Caf&eacute; &#0;1</title></item>
            <item><title>Bad \u{1}</title></item><item><title>Tom & Jerry</title></item></channel></rss>";
        let (before, after) = xml.split_once('\u{1}').unwrap();
        let body = [before.as_bytes(), b"\xe9", after.as_bytes()].concat();
        let router = axum::Router::new().fallback(move || async move { body });
        let url = serve(router).await;
        let good = Endpoint {
            url: &url,
            api_key: "good",
        };
        let client = Client::new().unwrap();
        let items = client.search(&good, &[("t", "search")]).await.unwrap();
        let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Caf&eacute; &#0;1", "Bad \u{fffd}", "Tom & Jerry"]);
    }

    #[test]
    fn reads_dates() {
        assert_eq!(
            rfc2822("Sat, 24 Oct 2026 10:00:00 +0000"),
            Some(1_792_836_000)
        );
        assert_eq!(rfc2822("24 Oct 2026 12:00:00 +0200"), Some(1_792_836_000));
        assert_eq!(rfc2822("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(rfc2822("Tue, 29 Feb 2000 23:59 -0100"), Some(951_872_340));
        assert_eq!(rfc2822("yesterday"), None);
        // An absurd year from a hostile feed is refused, not overflowed.
        assert_eq!(
            rfc2822("Sat, 24 Oct 99999999999999999 10:00:00 +0000"),
            None
        );
    }

    async fn serve(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}/1/api")
    }

    #[tokio::test]
    async fn an_indexer_that_answers_429_is_left_alone_as_long_as_it_asks() {
        use axum::extract::OriginalUri;
        use axum::http::{StatusCode, header};
        use axum::response::IntoResponse;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        let router = axum::Router::new().fallback(move |OriginalUri(uri): OriginalUri| {
            let counted = counted.clone();
            async move {
                counted.fetch_add(1, Ordering::SeqCst);
                // The second indexer says how long to wait: two minutes; the first doesn't.
                let mut answer = StatusCode::TOO_MANY_REQUESTS.into_response();
                if uri.path().starts_with("/2/") {
                    let wait = "120".parse().unwrap();
                    answer.headers_mut().insert(header::RETRY_AFTER, wait);
                }
                answer
            }
        });
        let url = serve(router).await;
        let client = Client::new().unwrap();
        let first = Endpoint {
            url: &url,
            api_key: "",
        };
        let params = [("t", "search"), ("cat", "5070")];
        let ten_minutes = Error::Limited {
            wait: Duration::from_secs(600),
        };
        let limited = client.search_as(Kind::Nyaa, &first, &params).await;
        assert_eq!(
            limited.unwrap_err(),
            ten_minutes,
            "no Retry-After: ten minutes"
        );
        assert_eq!(
            ten_minutes.to_string(),
            "the indexer answered 429 (too many requests); it isn't asked again for 10 minutes"
        );
        // Asked again, by a search or the next sync, through the proxy or not: not sent, and
        // said why.
        let again = client.search_as(Kind::Nyaa, &first, &params).await;
        let Err(Error::Resting { left }) = again else {
            panic!("{again:?}");
        };
        assert!(left > Duration::from_secs(590) && left <= Duration::from_secs(600));
        assert_eq!(
            Error::Resting { left }.to_string(),
            "not asked: the indexer answered 429 (too many requests) a short while ago; it's \
             asked again in 10 minutes"
        );
        let elsewhere = Client::new().unwrap().through(true);
        assert!(matches!(
            elsewhere.search_as(Kind::Nyaa, &first, &params).await,
            Err(Error::Resting { .. })
        ));
        assert_eq!(
            asked.load(Ordering::SeqCst),
            1,
            "a resting indexer is sent nothing"
        );
        // Another indexer on the same server is its own: asked, and rests as long as it says.
        let second_url = url.replace("/1/api", "/2/api");
        let second = Endpoint {
            url: &second_url,
            api_key: "key",
        };
        assert_eq!(
            client
                .search_as(Kind::Torznab, &second, &params)
                .await
                .unwrap_err(),
            Error::Limited {
                wait: Duration::from_secs(120)
            }
        );
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // A search-all-missing run reads both as the indexer having reached its limit.
        for said in [ten_minutes, Error::Resting { left }] {
            assert!(
                crate::search_missing::says_limit(&said.to_string()),
                "{said}"
            );
        }
    }

    #[tokio::test]
    async fn sends_the_key_and_keeps_it_out_of_errors() {
        use axum::extract::Query;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use std::collections::HashMap;

        let router =
            axum::Router::new().fallback(|Query(q): Query<HashMap<String, String>>| async move {
                match (
                    q.get("apikey").map(String::as_str),
                    q.get("t").map(String::as_str),
                ) {
                    (Some("secret-key"), Some("caps")) => {
                        include_str!("../tests/fixtures/prowlarr/caps.xml").into_response()
                    }
                    (Some("secret-key"), Some("search")) => StatusCode::GONE.into_response(),
                    (Some("secret-key"), _) => {
                        axum::response::Redirect::to("http://127.0.0.1:9/elsewhere").into_response()
                    }
                    _ => StatusCode::UNAUTHORIZED.into_response(),
                }
            });
        let url = serve(router).await;
        let client = Client::new().unwrap();
        let good = Endpoint {
            url: &url,
            api_key: "secret-key",
        };
        assert_eq!(client.caps(&good).await.unwrap().categories.len(), 5);
        assert_eq!(
            client.search(&good, &[("t", "search")]).await.unwrap_err(),
            Error::Disabled
        );
        assert_eq!(
            client.search(&good, &[("t", "movie")]).await.unwrap_err(),
            Error::Status(303)
        );
        let bad = Endpoint {
            url: &url,
            api_key: "wrong",
        };
        assert_eq!(client.caps(&bad).await.unwrap_err(), Error::Rejected);
        // Nothing listens on port 9: the error names no URL, so no key.
        let gone = Endpoint {
            url: "http://127.0.0.1:9/1/api",
            api_key: "secret-key",
        };
        let err = client.caps(&gone).await.unwrap_err();
        assert!(matches!(err, Error::Unreachable(_)), "{err}");
        assert!(!err.to_string().contains("secret-key"), "{err}");
    }

    /// A feed with no key set is sent no `apikey` at all. A 401 or 403 is put down to the key
    /// only when the indexer says so (Torznab's error 100); a bot check's page is the site
    /// refusing the request.
    #[tokio::test]
    async fn sends_a_key_only_when_set_and_blames_it_only_when_told() {
        use axum::extract::{OriginalUri, Query};
        use axum::response::IntoResponse;
        use std::collections::HashMap;

        let keys: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let router = axum::Router::new().fallback({
            let keys = keys.clone();
            move |OriginalUri(uri): OriginalUri, Query(q): Query<HashMap<String, String>>| async move {
                let key = q.get("apikey").cloned();
                keys.lock().unwrap().push(key.clone());
                let caps = include_str!("../tests/fixtures/prowlarr/caps.xml");
                let bot_check = "<html><title>Just a moment...</title></html>";
                let wrong_key =
                    r#"<?xml version="1.0"?><error code="100" description="Incorrect user credentials"/>"#;
                match (uri.path(), key.as_deref()) {
                    ("/open/api", None) => caps.into_response(),
                    ("/checked/api", _) => {
                        (axum::http::StatusCode::FORBIDDEN, bot_check).into_response()
                    }
                    ("/keyed/api", Some("right")) => caps.into_response(),
                    _ => (axum::http::StatusCode::FORBIDDEN, wrong_key).into_response(),
                }
            }
        });
        let url = serve(router).await;
        let at = |path: &str| url.replace("/1/api", path);
        let client = Client::new().unwrap();
        let caps = |url: String, api_key: &'static str| {
            let client = client.clone();
            async move { client.caps(&Endpoint { url: &url, api_key }).await }
        };

        for blank in ["", "  "] {
            assert!(caps(at("/open/api"), blank).await.is_ok());
        }
        assert_eq!(*keys.lock().unwrap(), [None, None], "no apikey parameter");

        let checked = caps(at("/checked/api"), "").await.unwrap_err();
        assert_eq!(
            checked,
            Error::Refused {
                status: 403,
                key_sent: false
            }
        );
        assert_eq!(
            checked.to_string(),
            "the indexer refused the request (HTTP 403); it may want an API key, or check for a browser before its feed"
        );
        let checked = caps(at("/checked/api"), "right").await.unwrap_err();
        assert_eq!(
            checked,
            Error::Refused {
                status: 403,
                key_sent: true
            }
        );
        assert!(
            checked
                .to_string()
                .contains("without saying the API key is wrong"),
            "{checked}"
        );

        assert!(caps(at("/keyed/api"), "right").await.is_ok());
        let wrong = caps(at("/keyed/api"), "wrong").await.unwrap_err();
        assert_eq!(wrong, Error::Rejected);
        assert_eq!(wrong.to_string(), "the indexer rejected the API key");
    }

    #[tokio::test]
    async fn stops_reading_past_the_size_limit() {
        let router = axum::Router::new().fallback(|| async { "x".repeat(MAX_RESPONSE_BYTES + 1) });
        let url = serve(router).await;
        let endpoint = Endpoint {
            url: &url,
            api_key: "k",
        };
        assert_eq!(
            Client::new().unwrap().caps(&endpoint).await.unwrap_err(),
            Error::TooLarge
        );
    }

    const APIBAY_SEARCH: &str = r#"[{"id":"75005578","name":"Dune Part Two (2024) [1080p] [WEBRip]","info_hash":"2770FE270845674966E184BE60ED1BE0FE494F3A",
        "leechers":"168","seeders":"1197","size":"2968337547","num_files":"3","username":"x","added":"1712378383","status":"vip",
        "category":"207","imdb":"tt15239678"},
        {"id":"1","name":"Some Album","info_hash":"0123456789ABCDEF0123456789ABCDEF01234567","leechers":"0","seeders":"5",
        "size":"1","added":"0","category":"101","imdb":""},
        {"id":"2","name":"Bad hash","info_hash":"zz","leechers":"0","seeders":"5","size":"1","added":"0","category":"207"}]"#;

    #[test]
    fn reads_the_pirate_bays_results() {
        let items = parse_apibay(APIBAY_SEARCH).unwrap();
        assert_eq!(items.len(), 1, "only video, with a real hash");
        let dune = &items[0];
        assert_eq!(
            (dune.seeders, dune.peers, dune.size, dune.published),
            (Some(1197), Some(168), Some(2968337547), Some(1712378383))
        );
        assert_eq!(dune.categories, [2040]);
        assert_eq!(dune.imdb_id.as_deref(), Some("15239678"));
        assert_eq!(
            dune.infohash.as_deref(),
            Some("2770fe270845674966e184be60ed1be0fe494f3a")
        );
        let link = dune.download_url.as_deref().unwrap();
        assert!(
            link.starts_with("magnet:?xt=urn:btih:2770fe27")
                && link.contains("&dn=Dune%20Part%20Two"),
            "{link}"
        );
        assert_eq!(
            crate::deluge::magnet_hash(link).as_deref(),
            Some("2770fe270845674966e184be60ed1be0fe494f3a")
        );
        // Its lists give numbers; "No results returned" is a row with id 0.
        let listed = parse_apibay(
            r#"[{"id":84843196,"info_hash":"3D5539172BB52ED6A019751B16EEBF2D9B2DDD56","category":208,"name":"Show S01E01 1080p",
                "size":1000,"seeders":3,"leechers":1,"added":1700000000},
               {"id":"0","name":"No results returned","info_hash":"0000000000000000000000000000000000000000","category":"0"}]"#,
        )
        .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].categories, [5040]);
        assert!(parse_apibay("<html>").is_err());
    }

    const NYAA: &str = r#"<rss xmlns:atom="http://www.w3.org/2005/Atom" xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0"><channel>
        <item><title>[SubsPlease] Frieren - 05 (1080p) [ABCD1234].mkv</title><link>https://nyaa.si/download/1.torrent</link>
        <guid isPermaLink="true">https://nyaa.si/view/1</guid><pubDate>Fri, 06 Oct 2023 16:30:00 -0000</pubDate>
        <nyaa:seeders>812</nyaa:seeders><nyaa:leechers>9</nyaa:leechers><nyaa:downloads>40000</nyaa:downloads>
        <nyaa:infoHash>F7JBGPZI7PJJAINXOXAXZDQ46WWOXGQVABCDEF12</nyaa:infoHash><nyaa:categoryId>1_2</nyaa:categoryId>
        <nyaa:size>1.4 GiB</nyaa:size></item></channel></rss>"#;

    #[test]
    fn reads_nyaas_feed() {
        let items = parse_items(NYAA).unwrap();
        let item = &items[0];
        assert_eq!(
            item.download_url.as_deref(),
            Some("https://nyaa.si/download/1.torrent")
        );
        assert_eq!((item.seeders, item.peers), (Some(812), Some(9)));
        assert_eq!(item.size, Some(1503238554));
        assert!(item.infohash.is_some() && item.published.is_some());
        assert_eq!(
            strip_numbers("Frieren Beyond Journeys End S01E05"),
            "Frieren Beyond Journeys End"
        );
        assert_eq!(strip_numbers("Show S02"), "Show");
        assert_eq!(strip_numbers("Suzume 2022"), "Suzume");
        assert_eq!(strip_numbers("Steins Gate"), "Steins Gate");
        assert_eq!(strip_numbers("1917"), "1917");
    }

    #[test]
    fn nyaa_keeps_a_series_number_from_the_first_and_drops_a_films_year() {
        assert_eq!(nyaa_words("One Piece 1050", false), "One Piece 1050");
        assert_eq!(nyaa_words("One Piece 950", false), "One Piece 950");
        assert_eq!(nyaa_words("One Piece S21E120", false), "One Piece");
        assert_eq!(nyaa_words("Suzume 2022", true), "Suzume");
        assert_eq!(nyaa_words("Frieren", false), "Frieren");
    }

    /// The Pirate Bay's API and Nyaa's feed, faked; requests are logged.
    async fn trackers() -> (String, Arc<Mutex<Vec<String>>>) {
        use axum::extract::{OriginalUri, State};
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let router = axum::Router::new()
            .fallback(|State(log): State<Arc<Mutex<Vec<String>>>>, OriginalUri(uri): OriginalUri| async move {
                let path = uri.to_string();
                log.lock().unwrap().push(path.clone());
                if path.starts_with("/q.php") {
                    APIBAY_SEARCH.to_owned()
                } else if path.starts_with("/precompiled/data_top100_48h_208.json") {
                    r#"[{"id":5,"info_hash":"3D5539172BB52ED6A019751B16EEBF2D9B2DDD56","category":208,"name":"Show S01E01 1080p"}]"#.to_owned()
                } else if path.starts_with("/precompiled/") {
                    "[]".to_owned()
                } else {
                    NYAA.to_owned()
                }
            })
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (url, log)
    }

    #[tokio::test]
    async fn searches_trackers_of_every_kind_with_torznab_parameters() {
        let (url, log) = trackers().await;
        let client = Client::new().unwrap();
        let endpoint = Endpoint {
            url: &url,
            api_key: "",
        };
        // A film by its IMDb id.
        let found = client
            .search_as(
                Kind::Apibay,
                &endpoint,
                &[("t", "movie"), ("cat", "2000,2040"), ("imdbid", "15239678")],
            )
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(log.lock().unwrap()[0].starts_with("/q.php?q=tt15239678&cat=200"));
        // TV only: the film is left out.
        let tv = client
            .search_as(
                Kind::Apibay,
                &endpoint,
                &[("t", "search"), ("cat", "5000,5040"), ("q", "Dune")],
            )
            .await
            .unwrap();
        assert!(tv.is_empty());
        // Newest, for TV: the 48-hour lists of TV categories only.
        log.lock().unwrap().clear();
        let newest = client
            .search_as(
                Kind::Apibay,
                &endpoint,
                &[("t", "search"), ("cat", "5000,5040")],
            )
            .await
            .unwrap();
        assert_eq!(newest.len(), 1);
        let asked = log.lock().unwrap().clone();
        assert_eq!(asked.len(), 3, "{asked:?}");
        assert!(
            asked
                .iter()
                .all(|p| p.contains("_205.") || p.contains("_208.") || p.contains("_212."))
        );
        // Nyaa by title, English-translated anime.
        log.lock().unwrap().clear();
        let anime = client
            .search_as(
                Kind::Nyaa,
                &endpoint,
                &[("t", "search"), ("cat", "5070"), ("q", "Frieren S01E05")],
            )
            .await
            .unwrap();
        assert_eq!(anime[0].categories, [5070, 2000]);
        let asked = log.lock().unwrap()[0].clone();
        assert!(
            asked.contains("page=rss")
                && asked.contains("c=1_2")
                && asked.contains("q=Frieren")
                && !asked.contains("S01E05"),
            "{asked}"
        );
    }

    #[tokio::test]
    async fn books_comics_and_audiobooks_are_searched_in_their_own_categories() {
        assert_eq!(apibay_categories(&[7000, 7020]).0, "600");
        assert_eq!(apibay_categories(&[7030]).1, [(601, 7020), (602, 7030)]);
        assert_eq!(apibay_categories(&[3030]), ("100", &[(102, 3030)][..]));
        assert_eq!(apibay_categories(&[3000, 3040]).0, "100");
        assert_eq!(
            apibay_categories(&[3000, 3030]).1,
            [(101, 3000), (104, 3040)]
        );
        assert_eq!(apibay_categories(&[7020, 2000]).0, "200");
        assert_eq!(apibay_categories(&[]).0, "200");

        let (url, log) = trackers().await;
        let client = Client::new().unwrap();
        let endpoint = Endpoint {
            url: &url,
            api_key: "",
        };
        client
            .search_as(
                Kind::Apibay,
                &endpoint,
                &[
                    ("t", "search"),
                    ("cat", "7000,7020"),
                    ("q", "Frank Herbert Dune"),
                ],
            )
            .await
            .unwrap();
        assert!(
            log.lock().unwrap()[0].ends_with("&cat=600"),
            "{:?}",
            log.lock().unwrap()
        );
        // Manga in Nyaa's English-translated Literature, its words as asked.
        log.lock().unwrap().clear();
        let manga = client
            .search_as(
                Kind::Nyaa,
                &endpoint,
                &[("t", "search"), ("cat", "7030"), ("q", "Berserk 2022")],
            )
            .await
            .unwrap();
        assert!(manga.iter().all(|item| item.categories == [7030]));
        assert!(!manga.is_empty());
        let asked = log.lock().unwrap()[0].clone();
        assert!(
            asked.contains("c=3_1") && asked.contains("q=Berserk+2022"),
            "{asked}"
        );
    }

    const UINDEX: &str = include_str!("../tests/fixtures/uindex/search.html");

    #[test]
    fn reads_uindexs_results() {
        let now = 1_792_950_000;
        let items = parse_uindex(UINDEX, now).unwrap();
        assert_eq!(items.len(), 3);
        let first = &items[0];
        assert!(
            first.title.starts_with("Dune Part Two 2024"),
            "{}",
            first.title
        );
        assert!(!first.title.contains("<mark>"));
        assert_eq!((first.seeders, first.peers), (Some(336), Some(45)));
        assert_eq!(
            first.size,
            Some((34.26f64 * 1024.0 * 1024.0 * 1024.0).round() as u64)
        );
        assert_eq!(first.categories, [2000]);
        assert_eq!(
            first.infohash.as_deref(),
            Some("468b01356a39b6e5226e1c7ff6edffc55eaa9da4")
        );
        assert!(first.guid.as_deref().unwrap().starts_with("uindex:"));
        let age = now - first.published.unwrap();
        assert!(
            (age - (1.5 * 365.0 * 86_400.0) as i64).abs() < 86_400,
            "{age}"
        );
        // TV and anime map to Torznab's; music and the rest are left out.
        let tv = UINDEX
            .replacen("/search.php?c=1\"", "/search.php?c=2\"", 1)
            .replacen("/search.php?c=1\"", "/search.php?c=4\"", 1);
        let cats: Vec<Vec<i64>> = parse_uindex(&tv, now)
            .unwrap()
            .into_iter()
            .map(|i| i.categories)
            .collect();
        assert_eq!(cats, [vec![5000], vec![2000]]);
        // A page without the table (a challenge, a redesign) is an error, not "nothing found".
        assert!(matches!(
            parse_uindex("<html><title>Just a moment...</title></html>", now),
            Err(Error::Malformed(_))
        ));
        assert_eq!(ago("3 hours ago", 10_000), Some(10_000 - 3 * 3600));
        assert_eq!(ago("an hour ago", 10_000), Some(10_000 - 3600));
        assert_eq!(ago("yesterday", 10_000), None);
    }

    const UINDEX_2026_12: &str = include_str!("../tests/fixtures/uindex/search-2026-12.html");

    #[test]
    fn reads_uindexs_results_in_its_december_2026_layout() {
        let now = 1_797_000_000;
        let items = parse_uindex(UINDEX_2026_12, now).unwrap();
        // Music is left out, and so is a row with no magnet link.
        assert_eq!(items.len(), 2);
        let first = &items[0];
        assert_eq!(first.title, "Dune Part Two 2024 1080p BluRay x264-GRP");
        assert_eq!((first.seeders, first.peers), (Some(336), Some(45)));
        assert_eq!(
            first.size,
            Some((34.26f64 * 1024.0 * 1024.0 * 1024.0).round() as u64)
        );
        assert_eq!(first.categories, [2000]);
        assert_eq!(
            first.infohash.as_deref(),
            Some("468b01356a39b6e5226e1c7ff6edffc55eaa9da4")
        );
        assert_eq!(first.guid.as_deref(), Some("uindex:6755052"));
        // 2026-12-08 16:28 UTC.
        assert_eq!(first.published, Some(1_796_747_280));
        // A category link with more in its query string than c.
        assert_eq!(items[1].categories, [5000]);
        assert_eq!(items[1].published, Some(1_796_029_500));
        assert_eq!(other_kinds::utc_minute("2026-12-08 16:28 GMT+1"), None);
        assert_eq!(other_kinds::utc_minute("2026-13-08 16:28 UTC"), None);
        // What a page without the table says.
        let err = parse_uindex("<html><title>Just a moment...</title></html>", now).unwrap_err();
        assert!(err.to_string().contains("Cloudflare's check"), "{err}");
        assert!(!err.to_string().contains("Torznab"), "{err}");
    }

    /// A Torznab feed as FlareSolverr 3.5's Chrome hands it back: escaped text in a `<pre>`.
    const FEED_IN_CHROME: &str = r#"<html><head><meta name="color-scheme" content="light dark"></head><body><pre style="word-wrap: break-word; white-space: pre-wrap;">&lt;?xml version="1.0" encoding="UTF-8"?&gt;
&lt;rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"&gt;&lt;channel&gt;&lt;title&gt;Test feed&lt;/title&gt;
&lt;item&gt;&lt;title&gt;Some Show - 01 [1080p] Tom &amp;amp; Jerry&lt;/title&gt;&lt;guid&gt;abc&lt;/guid&gt;&lt;link&gt;https://example.com/a.torrent&lt;/link&gt;&lt;size&gt;1234&lt;/size&gt;&lt;pubDate&gt;Sat, 01 Nov 2026 10:00:00 +0000&lt;/pubDate&gt;&lt;enclosure url="https://example.com/a.torrent" length="1234" type="application/x-bittorrent"/&gt;&lt;torznab:attr name="seeders" value="5"/&gt;&lt;torznab:attr name="category" value="5070"/&gt;&lt;/item&gt;
&lt;/channel&gt;&lt;/rss&gt;
</pre></body></html>"#;

    #[test]
    fn a_feed_shown_by_chrome_is_read_as_the_feed() {
        let items = parse_items(&feed_in(FEED_IN_CHROME)).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Some Show - 01 [1080p] Tom & Jerry");
        assert_eq!(items[0].categories, [5070]);
        // A browser that keeps the XML: nothing to undo.
        let raw = feed_in(FEED_IN_CHROME);
        assert_eq!(feed_in(&raw), raw);
    }

    #[tokio::test]
    async fn a_refused_feed_is_fetched_through_flaresolverr() {
        let (url, log) = crate::flaresolverr::testing::start(FEED_IN_CHROME).await;
        let flaresolverr = crate::flaresolverr::Client::new(&url).unwrap();
        let feed = feed_through(
            &flaresolverr,
            "https://feed.example/api",
            &[("t", "search"), ("q", "Some Show")],
        )
        .await
        .unwrap();
        assert_eq!(parse_items(&feed).unwrap().len(), 1);
        assert_eq!(
            log.lock().unwrap()[0],
            "https://feed.example/api?t=search&q=Some+Show"
        );
    }

    /// AnimeTosho's feed since 2026, as it answers directly (403) and through FlareSolverr (200).
    const FEED_DISABLED: &str = r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd"><html xmlns="http://www.w3.org/1999/xhtml" dir="ltr"><head><meta http-equiv="Content-Type" content="text/html; charset=UTF-8" /><meta name="robots" content="noindex" /><title>Error</title><link rel="stylesheet" type="text/css" href="https://feed.example/subpage.css" /></head><body><div class="errorbox"><h2>Feed disabled</h2><div class="message">Feed disabled</div></div></body></html>"#;

    #[tokio::test]
    async fn a_feed_turned_off_says_so_rather_than_failing_to_parse() {
        let (url, _) = crate::flaresolverr::testing::start(FEED_DISABLED).await;
        let flaresolverr = crate::flaresolverr::Client::new(&url).unwrap();
        let page = feed_through(
            &flaresolverr,
            "https://feed.example/api",
            &[("t", "search")],
        )
        .await
        .unwrap();
        let said = parse_items(&page).unwrap_err();
        assert_eq!(said, Error::WebPage("Feed disabled".into()));
        assert_eq!(
            said.to_string(),
            "the indexer answered a web page, not a feed: Feed disabled"
        );
        assert_eq!(parse_caps(FEED_DISABLED).unwrap_err(), said);
    }

    #[tokio::test]
    async fn searches_uindex_through_flaresolverr() {
        let (url, log) = crate::flaresolverr::testing::start(UINDEX).await;
        let flaresolverr = crate::flaresolverr::Client::new(&url).unwrap();
        let found = search_uindex(
            &flaresolverr,
            "https://uindex.org",
            Some("Dune Part Two"),
            &[2000, 2040],
        )
        .await
        .unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(
            log.lock().unwrap()[0],
            "https://uindex.org/search.php?search=Dune+Part+Two&c=0"
        );
        let tv_only = search_uindex(&flaresolverr, "https://uindex.org", None, &[5000])
            .await
            .unwrap();
        assert!(tv_only.is_empty());
        assert_eq!(
            log.lock().unwrap()[1],
            "https://uindex.org/search.php?search=&c=0",
            "newest"
        );
        // Without FlareSolverr set, it says what's missing.
        let client = Client::new().unwrap();
        let endpoint = Endpoint {
            url: "https://uindex.org",
            api_key: "",
        };
        if !has_flaresolverr() {
            let err = client
                .search_as(Kind::Uindex, &endpoint, &[("t", "search"), ("cat", "2000")])
                .await
                .unwrap_err();
            assert!(err.to_string().contains("MELETE_FLARESOLVERR_URL"));
        }
    }
}
