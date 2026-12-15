//! Downloading the models' files from Helicon's releases, the project's own (`docs/LOCAL-AI.md`
//! rule 4), only when an admin asks on the Local AI page and only with
//! `MELETE_LOCAL_AI_DOWNLOAD` on (off by default). The one place the local AI reaches outside
//! the server. Each file comes from the release this version of Melete names
//! ([`HELICON_VERSION`]), by the name the [`catalogue`](super::catalogue) gives it: no address
//! is ever taken from a user. A request carries Melete's name and version as its User-Agent and
//! nothing else about the server (no cookies, no tokens), redirects are followed only to
//! GitHub's own hosts, over https, and the service can go through the proxy
//! (`MELETE_PROXY_MODELS`).
//!
//! A file is written to a hidden part file beside where it goes, resumed by an HTTP range after
//! an interruption, and moved into place only once its size and SHA-256 are the catalogue's;
//! one that isn't is deleted and never used. Files placed by hand work as before.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::{StatusCode, Url, header};
use sqlx::SqlitePool;

use super::catalogue::{File, HELICON_VERSION};
use super::files;

pub mod queue;

#[cfg(test)]
mod tests;

/// Whether an admin may download the models' files (`MELETE_LOCAL_AI_DOWNLOAD`); off by default.
pub const SETTING: &str = "MELETE_LOCAL_AI_DOWNLOAD";

/// The hosts a download may be sent to: GitHub, which redirects a release's file to one of its
/// file hosts (`release-assets.githubusercontent.com` today, `objects.githubusercontent.com`
/// before).
const GITHUB_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Whether an admin turned downloading on.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn on(pool: &SqlitePool) -> sqlx::Result<bool> {
    Ok(crate::settings::value(pool, SETTING).await?.as_deref() == Some("on"))
}

/// Where files are downloaded from, and how patiently.
#[derive(Debug, Clone)]
pub struct Source {
    /// The release's address; a file's is this, a slash and its name.
    base: String,
    /// The hosts it and its redirects may be on.
    hosts: Vec<String>,
    /// Whether only https is spoken (always, outside tests).
    https_only: bool,
    /// How many times a file is tried before it's given up on.
    tries: u32,
    /// The wait before the second try; doubled before each one after.
    backoff: Duration,
}

impl Default for Source {
    /// Helicon's release for this version of Melete, on GitHub.
    fn default() -> Self {
        Self {
            base: format!("https://github.com/Virel0/Helicon/releases/download/v{HELICON_VERSION}"),
            hosts: GITHUB_HOSTS.iter().map(|h| (*h).to_owned()).collect(),
            https_only: true,
            tries: 4,
            backoff: Duration::from_secs(5),
        }
    }
}

impl Source {
    /// A fake release at `base` (plain http on 127.0.0.1), retried at once, for tests.
    #[cfg(test)]
    pub fn local(base: String) -> Self {
        Self {
            base,
            hosts: vec!["127.0.0.1".into()],
            https_only: false,
            tries: 3,
            backoff: Duration::from_millis(1),
        }
    }

    /// The address of `file`.
    pub fn url(&self, file: &File) -> String {
        format!("{}/{}", self.base, file.name)
    }

    /// Whether a request may go to `url`: one of the hosts, over https outside tests.
    fn allows(&self, url: &Url) -> bool {
        let scheme = url.scheme() == "https" || (!self.https_only && url.scheme() == "http");
        let host = url.host_str().unwrap_or_default();
        scheme && self.hosts.iter().any(|h| h == host)
    }
}

/// Whether `name` is a plain file name: letters, digits, dots, dashes and underscores, not
/// starting with a dot, so it can only ever name a file in the models folder itself.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// The hidden file `file` is written to until it's checked.
pub fn part_path(folder: &Path, file: &File) -> PathBuf {
    folder.join(format!(".{}.part", file.name))
}

/// What went wrong with one try: worth trying again, or not.
enum Failed {
    Again(anyhow::Error),
    Final(anyhow::Error),
}

/// A client for one release.
pub struct Client {
    http: crate::proxy::Http,
    source: Source,
}

impl Client {
    /// A client for `source`.
    ///
    /// # Errors
    ///
    /// Only when the HTTP client can't be made.
    pub fn new(source: Source) -> anyhow::Result<Self> {
        let policy_source = source.clone();
        let policy = move || {
            let source = policy_source.clone();
            reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("too many redirects")
                } else if source.allows(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.error("redirected to a host that isn't GitHub's")
                }
            })
        };
        let https_only = source.https_only;
        let http = crate::proxy::Http::new(crate::proxy::Service::Models, move |b| {
            b.connect_timeout(Duration::from_secs(30))
                .read_timeout(Duration::from_secs(60))
                .redirect(policy())
                .referer(false)
                .https_only(https_only)
                .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
        })?;
        Ok(Self { http, source })
    }

    /// Downloads `file` into `folder`, resuming a part file left by an earlier try, telling
    /// `seen` how many of its bytes are here as they come. The folder is made when it's
    /// missing, inside a folder that's there.
    ///
    /// # Errors
    ///
    /// When the name isn't plain, there isn't room, every try failed, or what came isn't the
    /// catalogue's file (then it's deleted).
    pub async fn fetch(
        &self,
        folder: &Path,
        file: &File,
        mut seen: impl FnMut(u64),
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            plain_name(file.name),
            "{:?} isn't a plain file name",
            file.name
        );
        make_folder(folder)?;
        let part = part_path(folder, file);
        let have = part_length(&part, file)?;
        room(folder, file.bytes - have)?;
        let mut tried = 0;
        loop {
            tried += 1;
            match self.once(&part, file, &mut seen).await {
                Ok(()) => break,
                Err(Failed::Again(err)) if tried < self.source.tries => {
                    let wait = self.source.backoff * 2_u32.pow(tried - 1);
                    tracing::info!(
                        file = file.name,
                        error = format!("{err:#}"),
                        "model download failed, trying again"
                    );
                    tokio::time::sleep(wait).await;
                }
                Err(Failed::Again(err) | Failed::Final(err)) => return Err(err),
            }
        }
        let checked = {
            let (part, file) = (part.clone(), *file);
            tokio::task::spawn_blocking(move || files::hashed(&part, &file)).await?
        };
        if let Err(state) = checked {
            let _ = std::fs::remove_file(&part);
            anyhow::bail!(
                "what came for {} isn't the listed file ({}), so it was deleted",
                file.name,
                match state {
                    files::State::WrongSize => "the wrong size",
                    files::State::WrongChecksum => "the wrong SHA-256",
                    _ => "unreadable",
                }
            );
        }
        std::fs::rename(&part, folder.join(file.name))?;
        Ok(())
    }

    /// One request for what's missing of `file`, written onto `part`.
    async fn once(
        &self,
        part: &Path,
        file: &File,
        seen: &mut impl FnMut(u64),
    ) -> Result<(), Failed> {
        let have = part_length(part, file).map_err(Failed::Final)?;
        if have == file.bytes {
            return Ok(());
        }
        let mut request = self.http.get(self.source.url(file));
        if have > 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let mut response = request.send().await.map_err(|err| {
            let last = err.is_redirect() || err.is_builder();
            let said = anyhow::anyhow!("Helicon's release: {}", err.without_url());
            if last {
                Failed::Final(said)
            } else {
                Failed::Again(said)
            }
        })?;
        let from = match response.status() {
            StatusCode::PARTIAL_CONTENT if resumes_at(response.headers(), have, file.bytes) => have,
            StatusCode::OK => 0,
            StatusCode::RANGE_NOT_SATISFIABLE | StatusCode::PARTIAL_CONTENT => {
                let _ = std::fs::remove_file(part);
                return Err(Failed::Again(anyhow::anyhow!(
                    "the release couldn't resume {}",
                    file.name
                )));
            }
            StatusCode::NOT_FOUND => {
                return Err(Failed::Final(anyhow::anyhow!(
                    "Helicon's release v{HELICON_VERSION} has no file {}",
                    file.name
                )));
            }
            status if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS => {
                return Err(Failed::Again(anyhow::anyhow!(
                    "Helicon's release answered {status}"
                )));
            }
            status => {
                return Err(Failed::Final(anyhow::anyhow!(
                    "Helicon's release answered {status}"
                )));
            }
        };
        let mut out = open_part(part, from).map_err(|err| Failed::Final(err.into()))?;
        let mut written = from;
        seen(written);
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(err) => {
                    let _ = out.flush();
                    return Err(Failed::Again(anyhow::anyhow!(
                        "Helicon's release: {}",
                        err.without_url()
                    )));
                }
            };
            // Never more than the catalogue's size: a longer answer isn't the file.
            if written + chunk.len() as u64 > file.bytes {
                drop(out);
                let _ = std::fs::remove_file(part);
                return Err(Failed::Final(anyhow::anyhow!(
                    "the release sent more of {} than its listed size, so it was deleted",
                    file.name
                )));
            }
            out.write_all(&chunk)
                .map_err(|err| Failed::Final(err.into()))?;
            written += chunk.len() as u64;
            seen(written);
        }
        out.sync_all().map_err(|err| Failed::Final(err.into()))?;
        if written < file.bytes {
            return Err(Failed::Again(anyhow::anyhow!(
                "the download of {} stopped short",
                file.name
            )));
        }
        Ok(())
    }
}

/// Whether a 206 answer's Content-Range starts at `have` of a file of `bytes`.
fn resumes_at(headers: &header::HeaderMap, have: u64, bytes: u64) -> bool {
    headers
        .get(header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes "))
        .and_then(|v| v.split_once('/'))
        .is_some_and(|(range, total)| {
            total.parse::<u64>().ok() == Some(bytes)
                && range
                    .split_once('-')
                    .is_some_and(|(start, _)| start.parse::<u64>().ok() == Some(have))
        })
}

/// The part file, opened to write from `from`: appended to, or emptied when that's 0.
fn open_part(part: &Path, from: u64) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    if from == 0 {
        options.write(true).create(true).truncate(true);
    } else {
        options.append(true);
    }
    options.open(part)
}

/// How much of `file` its part file holds; a part longer than the file is deleted.
fn part_length(part: &Path, file: &File) -> anyhow::Result<u64> {
    match std::fs::metadata(part) {
        Ok(meta) if meta.len() > file.bytes => {
            std::fs::remove_file(part)?;
            Ok(0)
        }
        Ok(meta) => Ok(meta.len()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(0),
        Err(err) => Err(err.into()),
    }
}

/// Makes the models folder when it's missing: only the folder itself, inside the data folder,
/// which must be there.
fn make_folder(folder: &Path) -> anyhow::Result<()> {
    match std::fs::create_dir(folder) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::AlreadyExists && folder.is_dir() => Ok(()),
        Err(err) => Err(anyhow::anyhow!("couldn't make the models folder: {err}")),
    }
}

/// Fails when the models folder's file system has less than `needed` bytes free.
fn room(folder: &Path, needed: u64) -> anyhow::Result<()> {
    let free = crate::disk::space(folder)?.free;
    anyhow::ensure!(
        free >= needed,
        "not enough room in the models folder: {needed} bytes are needed and {free} are free"
    );
    Ok(())
}
