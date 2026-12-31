//! The old Jellyfin server, asked only by an admin's import: `melete import aoide` for the
//! pictures of playlists whose artwork was a Jellyfin item, and `melete import jellyfin` for its
//! users and what each watched, and only when the admin running it gives the server's address
//! and API key for that run. Nothing is kept: the key is used for that run's requests, in
//! Jellyfin's own `Authorization` header (never in a URL), and each request names only what it
//! asks for. The server is the household's own, so it's reached direct, never through the
//! proxy. Redirects aren't followed, so the key goes to that server alone.

use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};

use crate::aoide::library::{IMAGE_TYPES, MAX_IMAGE_BYTES, looks_like};
use crate::config::Secret;

/// How long one image may take, start to end.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long the server may take to accept a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The most bytes one JSON answer may be: a page of items with their user data is far less.
pub const MAX_ANSWER_BYTES: usize = 32 * 1024 * 1024;

/// A client for one Jellyfin server, holding the key it was given.
pub struct Client {
    http: crate::proxy::Http,
    base: reqwest::Url,
    authorization: HeaderValue,
}

/// An image the server gave: JPEG, PNG or WebP, its bytes starting as that type does.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub mime: String,
}

/// Why an item's image wasn't fetched, in words that name neither the server's address nor
/// its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Failure {
    /// The id isn't a Jellyfin item id, so nothing was asked.
    NotAnId,
    /// No connection could be made, or it broke off.
    Unreachable,
    /// The server took longer than it may.
    TimedOut,
    /// The server has no such item, or the item no primary image.
    NotFound,
    /// The server turned the key down (401 or 403).
    KeyRefused,
    /// Any other answer that isn't the image (a redirect, a server error).
    Failed,
    /// The image is larger than Melete keeps for a playlist, or an answer larger than
    /// [`MAX_ANSWER_BYTES`].
    TooLarge,
    /// Not a JPEG, PNG or WebP image, by its type or its bytes.
    NotAnImage,
    /// An answer that isn't the JSON asked for.
    NotJson,
}

impl Failure {
    /// The reason, as the import's report gives it.
    pub fn reason(self) -> &'static str {
        match self {
            Failure::NotAnId => "not a Jellyfin item id",
            Failure::Unreachable => "server unreachable",
            Failure::TimedOut => "timed out",
            Failure::NotFound => "not found",
            Failure::KeyRefused => "API key refused",
            Failure::Failed => "server error",
            Failure::TooLarge => "larger than 5 MB",
            Failure::NotAnImage => "not a JPEG, PNG or WebP image",
            Failure::NotJson => "not the answer expected",
        }
    }
}

/// A Jellyfin item id: 32 hex digits, with or without a GUID's dashes.
fn is_item_id(id: &str) -> bool {
    let digits = id.bytes().filter(u8::is_ascii_hexdigit).count();
    digits == 32
        && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && (id.len() == 32 || id.len() == 36)
}

fn transport(err: &reqwest::Error) -> Failure {
    if err.is_timeout() {
        Failure::TimedOut
    } else {
        Failure::Unreachable
    }
}

impl Client {
    /// A client for the server at `address` (e.g. `http://192.168.1.10:8096`), asking with
    /// `key`. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// When the address isn't an http or https URL without a login, query or fragment, when the
    /// key can't be sent in a header, or when the HTTP client can't be built. The errors
    /// name neither.
    pub fn new(address: &str, key: &Secret) -> anyhow::Result<Self> {
        Self::with_timeout(address, key, TIMEOUT)
    }

    /// [`Client::new`], with each image allowed `timeout`.
    pub fn with_timeout(address: &str, key: &Secret, timeout: Duration) -> anyhow::Result<Self> {
        let base = reqwest::Url::parse(address.trim())
            .ok()
            .filter(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "the Jellyfin address must be an http or https URL, without a login, query or fragment"
                )
            })?;
        let key = key.expose().trim();
        let fits = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\');
        anyhow::ensure!(fits, "the Jellyfin API key given isn't one");
        let mut authorization = HeaderValue::from_str(&format!("MediaBrowser Token=\"{key}\""))
            .map_err(|_| anyhow::anyhow!("the Jellyfin API key given isn't one"))?;
        authorization.set_sensitive(true);
        let http =
            crate::proxy::Http::through(crate::outgoing::Purpose::Jellyfin, false, move |b| {
                b.timeout(timeout)
                    .connect_timeout(CONNECT_TIMEOUT.min(timeout))
                    .redirect(reqwest::redirect::Policy::none())
                    .user_agent(concat!("melete/", env!("CARGO_PKG_VERSION")))
            })?;
        Ok(Self {
            http,
            base,
            authorization,
        })
    }

    /// The JSON the server answers at `path` (its segments, under the address given) with
    /// `query`, at most [`MAX_ANSWER_BYTES`].
    pub async fn json(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<serde_json::Value, Failure> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Failure::Failed)?
            .pop_if_empty()
            .extend(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut response = self
            .http
            .get(url)
            .header(AUTHORIZATION, self.authorization.clone())
            .send()
            .await
            .map_err(|err| transport(&err))?;
        match response.status().as_u16() {
            200 => {}
            404 => return Err(Failure::NotFound),
            401 | 403 => return Err(Failure::KeyRefused),
            _ => return Err(Failure::Failed),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| transport(&err))? {
            if bytes.len() + chunk.len() > MAX_ANSWER_BYTES {
                return Err(Failure::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| Failure::NotJson)
    }

    /// The item's primary image, at most 5 MB and of a type Melete keeps for playlists.
    pub async fn primary_image(&self, item_id: &str) -> Result<Image, Failure> {
        if !is_item_id(item_id) {
            return Err(Failure::NotAnId);
        }
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Failure::Failed)?
            .pop_if_empty()
            .extend(["Items", item_id, "Images", "Primary"]);
        let mut response = self
            .http
            .get(url)
            .header(AUTHORIZATION, self.authorization.clone())
            .send()
            .await
            .map_err(|err| transport(&err))?;
        match response.status().as_u16() {
            200 => {}
            404 => return Err(Failure::NotFound),
            401 | 403 => return Err(Failure::KeyRefused),
            _ => return Err(Failure::Failed),
        }
        let mime = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(|v| v.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !IMAGE_TYPES.contains(&mime.as_str()) {
            return Err(Failure::NotAnImage);
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_IMAGE_BYTES as u64)
        {
            return Err(Failure::TooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| transport(&err))? {
            if bytes.len() + chunk.len() > MAX_IMAGE_BYTES {
                return Err(Failure::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        if !looks_like(&mime, &bytes) {
            return Err(Failure::NotAnImage);
        }
        Ok(Image { bytes, mime })
    }
}

#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::IntoResponse;

    /// The key the fake wants.
    pub const KEY: &str = "0123456789abcdef0123456789abcdef";
    /// A PNG the fake serves.
    pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake png";
    /// Items the fake serves a picture for.
    pub const FOUND: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    /// The same picture, under another item.
    pub const ALSO_FOUND: &str = "a2a2a2a2-a2a2-a2a2-a2a2-a2a2a2a2a2a2";
    /// Items the fake answers for in other ways.
    pub const MISSING: &str = "b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0";
    pub const OVERSIZED: &str = "c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0";
    /// Sent without a length, so only counting the bytes finds it too large.
    pub const OVERSIZED_STREAMED: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";
    pub const GIF: &str = "d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0";
    /// Said to be a PNG, but its bytes aren't one.
    pub const MISLABELLED: &str = "d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1";
    pub const SLOW: &str = "e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0";
    pub const REDIRECTED: &str = "f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0";

    /// What the fake was asked: each request's path, query, Authorization and User-Agent.
    #[derive(Debug, Clone)]
    pub struct Asked {
        pub path: String,
        pub query: Option<String>,
        pub authorization: String,
        pub user_agent: String,
    }

    /// A fake Jellyfin server under `/jf` (as one behind a path prefix), wanting [`KEY`].
    /// Returns its address and what it was asked.
    pub async fn start() -> (String, Arc<Mutex<Vec<Asked>>>) {
        let log: Arc<Mutex<Vec<Asked>>> = Arc::default();
        let router = axum::Router::new()
            .route(
                "/jf/Items/{id}/Images/Primary",
                axum::routing::get(
                    |State(log): State<Arc<Mutex<Vec<Asked>>>>,
                     Path(id): Path<String>,
                     uri: axum::http::Uri,
                     headers: HeaderMap| async move {
                        let header = |name| {
                            headers
                                .get(name)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or_default()
                                .to_owned()
                        };
                        log.lock().unwrap().push(Asked {
                            path: uri.path().to_owned(),
                            query: uri.query().map(str::to_owned),
                            authorization: header(header::AUTHORIZATION),
                            user_agent: header(header::USER_AGENT),
                        });
                        if header(header::AUTHORIZATION) != format!("MediaBrowser Token=\"{KEY}\"")
                        {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        let png = |bytes: Vec<u8>| {
                            ([(header::CONTENT_TYPE, "image/png")], bytes).into_response()
                        };
                        let mut large = PNG.to_vec();
                        large.resize(super::MAX_IMAGE_BYTES + 1, 0);
                        match id.as_str() {
                            FOUND | ALSO_FOUND => png(PNG.to_vec()),
                            OVERSIZED => png(large),
                            OVERSIZED_STREAMED => {
                                let chunks = large
                                    .chunks(64 * 1024)
                                    .map(|c| Ok::<_, std::io::Error>(c.to_vec()))
                                    .collect::<Vec<_>>();
                                let body = axum::body::Body::from_stream(
                                    futures_util::stream::iter(chunks),
                                );
                                ([(header::CONTENT_TYPE, "image/png")], body).into_response()
                            }
                            GIF => ([(header::CONTENT_TYPE, "image/gif")], b"GIF89a".to_vec())
                                .into_response(),
                            MISLABELLED => png(b"<html>".to_vec()),
                            SLOW => {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                png(PNG.to_vec())
                            }
                            REDIRECTED => (
                                StatusCode::FOUND,
                                [(
                                    header::LOCATION,
                                    "/jf/Items/a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1/Images/Primary",
                                )],
                            )
                                .into_response(),
                            _ => StatusCode::NOT_FOUND.into_response(),
                        }
                    },
                ),
            )
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/jf/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (address, log)
    }
}

#[cfg(test)]
mod tests;
