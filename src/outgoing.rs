//! What Melete sends outside itself, noted as it leaves so an admin can see it: every request of
//! the HTTP clients in [`crate::proxy`], and that a connection was made for what isn't HTTP (the
//! download server's SFTP, email, a nameserver asked during a certificate's DNS challenge).
//!
//! It's kept in memory only, never written down: the latest requests for a day, and how many
//! there were each hour for a week. A restart forgets it all. What could be a secret is left out
//! before anything is kept ([`blank`]): only what's known to be harmless is.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde::Serialize;

use crate::db::unix_now;
use crate::firewall;
use crate::proxy::{Service, Unreachable};

pub mod blank;

#[cfg(test)]
mod tests;

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Purpose {
    /// One of the services with a proxy switch.
    Service(Service),
    /// Indexers' feeds and searches.
    Indexers,
    /// Fetching the torrent file an indexer's result names.
    TorrentFiles,
    /// Let's Encrypt, for Melete's own certificate.
    Certificates,
    /// deSEC, for a certificate's DNS challenge.
    DnsRecords,
    /// A nameserver asked whether a DNS challenge's record is there yet.
    Nameserver,
    /// Alerts to the webhook set up.
    Webhook,
    /// Alerts through the mail server set up.
    Email,
    /// Gluetun's control server.
    Vpn,
    /// Check for leaks, on the VPN page.
    LeakCheck,
    /// The proxy's Test.
    ProxyTest,
    /// The proxy itself, for whatever goes through it: a permission of the firewall's, never a
    /// request's own purpose.
    Proxy,
    /// The old Jellyfin server, during an import.
    Jellyfin,
}

impl Purpose {
    /// Its name in the API.
    pub const fn key(self) -> &'static str {
        match self {
            Purpose::Service(service) => service.key(),
            Purpose::Indexers => "indexers",
            Purpose::TorrentFiles => "torrent_files",
            Purpose::Certificates => "certificates",
            Purpose::DnsRecords => "dns_records",
            Purpose::Nameserver => "nameserver",
            Purpose::Webhook => "webhook",
            Purpose::Email => "email",
            Purpose::Vpn => "vpn",
            Purpose::LeakCheck => "leak_check",
            Purpose::ProxyTest => "proxy_test",
            Purpose::Proxy => "proxy",
            Purpose::Jellyfin => "jellyfin",
        }
    }

    /// Its name for people.
    pub const fn name(self) -> &'static str {
        match self {
            Purpose::Service(service) => service.name(),
            Purpose::Indexers => "Indexers",
            Purpose::TorrentFiles => "Torrent files",
            Purpose::Certificates => "Let's Encrypt",
            Purpose::DnsRecords => "deSEC",
            Purpose::Nameserver => "Nameserver",
            Purpose::Webhook => "Alerts by webhook",
            Purpose::Email => "Alerts by email",
            Purpose::Vpn => "Gluetun",
            Purpose::LeakCheck => "Check for leaks",
            Purpose::ProxyTest => "Proxy test",
            Purpose::Proxy => "Proxy",
            Purpose::Jellyfin => "Old Jellyfin server",
        }
    }
}

/// How a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Sent, no answer yet.
    Waiting,
    Answered,
    /// It couldn't be sent, or no answer came.
    Failed,
    /// The firewall refused it, or where a redirect led.
    Refused,
}

/// A part of a request that may have been left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Named {
    pub name: String,
    /// None when it was left out, because it's a secret or could be one.
    pub value: Option<String>,
}

/// One request, or one connection of what isn't HTTP.
#[derive(Debug, Clone, Serialize)]
pub struct Sent {
    pub id: u64,
    /// Unix seconds.
    pub at: i64,
    pub purpose: &'static str,
    /// `GET`, `POST`, …; `SFTP`, `SMTP` or `DNS` for a connection.
    pub method: String,
    pub host: String,
    pub port: Option<u16>,
    /// Whether it goes through the proxy.
    pub proxied: bool,
    /// The path, `…` standing for parts that could be a secret.
    pub path: String,
    pub query: Vec<Named>,
    pub headers: Vec<Named>,
    /// How many bytes the body holds; None when that isn't known before it's sent.
    pub body_bytes: Option<u64>,
    /// The body's text, for services where it can't hold a password.
    pub body: Option<String>,
    pub outcome: Outcome,
    /// The answer's HTTP status.
    pub status: Option<u16>,
    /// How large the answer said it is.
    pub answer_bytes: Option<u64>,
    /// The hosts redirects led to, one after the other.
    pub redirected_to: Vec<String>,
    pub took_ms: Option<u64>,
}

/// What was sent for one purpose in an hour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Count {
    pub requests: u64,
    pub failed: u64,
    /// Those the firewall refused before they left, not among `requests`.
    pub refused: u64,
    /// Bytes of bodies sent, and of answers as they said.
    pub sent_bytes: u64,
    pub answer_bytes: u64,
}

/// How many requests are kept, and for how long.
const MOST: usize = 2_000;
const KEPT: i64 = 24 * 3600;
/// How long the hours' counts are kept.
const HOURS: i64 = 7 * 24;

/// What's been noted since the server started.
#[derive(Default)]
pub struct Log {
    next: u64,
    sent: VecDeque<Sent>,
    /// By the hour (Unix hours) and purpose.
    hours: BTreeMap<(i64, Purpose), Count>,
}

impl Log {
    /// Notes one that's about to leave, or was refused; its number, to say later how it ended.
    fn leaving(&mut self, purpose: Purpose, mut sent: Sent, now: i64) -> u64 {
        self.forget(now);
        self.next += 1;
        sent.id = self.next;
        sent.at = now;
        sent.purpose = purpose.key();
        let count = self
            .hours
            .entry((now.div_euclid(3600), purpose))
            .or_default();
        if sent.outcome == Outcome::Refused {
            count.refused += 1;
        } else {
            count.requests += 1;
            count.sent_bytes += sent.body_bytes.unwrap_or(0);
        }
        self.sent.push_back(sent);
        self.next
    }

    /// Notes how one ended. Counted with the hour it left in, unless that's forgotten.
    fn ended(&mut self, id: u64, purpose: Purpose, end: End) {
        let Ok(at) = self.sent.binary_search_by_key(&id, |sent| sent.id) else {
            return;
        };
        let sent = &mut self.sent[at];
        sent.outcome = match end.status {
            // Where a redirect led.
            _ if sent.outcome == Outcome::Refused => Outcome::Refused,
            Some(_) => Outcome::Answered,
            None if end.connected => Outcome::Answered,
            None => Outcome::Failed,
        };
        sent.status = end.status;
        sent.answer_bytes = end.answer_bytes;
        sent.took_ms = Some(end.took_ms);
        let hour = sent.at.div_euclid(3600);
        let failed = sent.outcome != Outcome::Answered;
        if let Some(count) = self.hours.get_mut(&(hour, purpose)) {
            count.failed += u64::from(failed);
            count.answer_bytes += end.answer_bytes.unwrap_or(0);
        }
    }

    /// Drops what's been kept long enough.
    fn forget(&mut self, now: i64) {
        while self
            .sent
            .front()
            .is_some_and(|sent| self.sent.len() >= MOST || sent.at < now - KEPT)
        {
            self.sent.pop_front();
        }
        let first = now.div_euclid(3600) - HOURS + 1;
        self.hours = self.hours.split_off(&(first, Purpose::FIRST));
    }

    /// The latest first: those before `before` when given, of one purpose when given.
    pub fn latest(&self, purpose: Option<&str>, before: Option<u64>, limit: usize) -> Vec<Sent> {
        self.sent
            .iter()
            .rev()
            .filter(|sent| before.is_none_or(|before| sent.id < before))
            .filter(|sent| purpose.is_none_or(|purpose| sent.purpose == purpose))
            .take(limit)
            .cloned()
            .collect()
    }

    /// What each hour sent for each purpose, the oldest first.
    pub fn hours(&self) -> impl Iterator<Item = (i64, Purpose, Count)> + '_ {
        self.hours
            .iter()
            .map(|((hour, purpose), count)| (hour * 3600, *purpose, *count))
    }
}

/// How a request ended.
#[derive(Debug, Default)]
struct End {
    status: Option<u16>,
    /// For what isn't HTTP: that the connection was made.
    connected: bool,
    answer_bytes: Option<u64>,
    took_ms: u64,
}

static LOG: LazyLock<Mutex<Log>> = LazyLock::new(Mutex::default);

/// The log, with what's too old dropped.
pub fn log() -> MutexGuard<'static, Log> {
    let mut log = lock();
    log.forget(unix_now());
    log
}

fn lock() -> MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(|e| e.into_inner())
}

tokio::task_local! {
    /// The request being sent, for the rule its redirects are followed by to name.
    static SENDING: (u64, Purpose);
}

/// Notes that the request being sent was sent on to `url`.
///
/// # Errors
///
/// When the firewall doesn't allow it for what the request is for.
pub fn sent_on(url: &reqwest::Url) -> Result<(), Unreachable> {
    let sending = SENDING.try_with(|sending| *sending);
    let Ok((id, purpose)) = sending else {
        // Nothing says what it's for, so nothing says it's allowed.
        return match firewall::rules().on {
            true => Err(Unreachable::NotAllowed),
            false => Ok(()),
        };
    };
    let to = url.host_str().unwrap_or_default();
    let allowed = firewall::check(purpose, to);
    let mut log = lock();
    if let Ok(at) = log.sent.binary_search_by_key(&id, |sent| sent.id) {
        let sent = &mut log.sent[at];
        sent.redirected_to.push(blank::host(purpose, to));
        if allowed.is_err() {
            sent.outcome = Outcome::Refused;
        }
    }
    allowed
}

/// One that has left, to say how it ended. Dropped before that (the asker gave up, or its own
/// deadline passed), it counts as failed.
pub struct Leaving {
    id: u64,
    purpose: Purpose,
    started: std::time::Instant,
    ended: bool,
}

impl Leaving {
    fn new(purpose: Purpose, sent: Sent) -> Leaving {
        Leaving {
            id: lock().leaving(purpose, sent, unix_now()),
            purpose,
            started: std::time::Instant::now(),
            ended: false,
        }
    }

    fn end(&mut self, mut end: End) {
        end.took_ms = self
            .started
            .elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX);
        self.ended = true;
        lock().ended(self.id, self.purpose, end);
    }

    /// Runs `request`, noting where redirects lead it as they're followed.
    pub async fn sending<F: Future>(&self, request: F) -> F::Output {
        SENDING.scope((self.id, self.purpose), request).await
    }

    /// It was answered, by `answer`.
    pub fn answered(mut self, answer: &reqwest::Response) {
        self.end(End {
            status: Some(answer.status().as_u16()),
            answer_bytes: answer.content_length(),
            ..End::default()
        });
    }

    /// For what isn't HTTP: whether the connection was made.
    pub fn connected(mut self, made: bool) {
        self.end(End {
            connected: made,
            ..End::default()
        });
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        if !self.ended {
            self.end(End::default());
        }
    }
}

/// Notes a request about to be sent.
pub fn request(purpose: Purpose, proxied: bool, request: &reqwest::Request) -> Leaving {
    Leaving::new(purpose, Sent::of(purpose, proxied, request))
}

/// Notes a request the firewall refused.
pub fn refused(purpose: Purpose, proxied: bool, request: &reqwest::Request) {
    let sent = Sent {
        outcome: Outcome::Refused,
        ..Sent::of(purpose, proxied, request)
    };
    lock().leaving(purpose, sent, unix_now());
}

/// Notes a connection about to be made for what isn't HTTP.
pub fn connection(
    purpose: Purpose,
    proxied: bool,
    method: &'static str,
    host: &str,
    port: u16,
) -> Leaving {
    Leaving::new(purpose, Sent::to(proxied, method, host, port))
}

/// Notes a connection the firewall refused.
pub fn refused_connection(
    purpose: Purpose,
    proxied: bool,
    method: &'static str,
    host: &str,
    port: u16,
) {
    let sent = Sent {
        outcome: Outcome::Refused,
        ..Sent::to(proxied, method, host, port)
    };
    lock().leaving(purpose, sent, unix_now());
}

impl Sent {
    /// `request` as it's kept.
    fn of(purpose: Purpose, proxied: bool, request: &reqwest::Request) -> Sent {
        let url = request.url();
        let body = request.body().and_then(reqwest::Body::as_bytes);
        Sent {
            method: request.method().to_string(),
            host: blank::host(purpose, url.host_str().unwrap_or_default()),
            port: url.port_or_known_default(),
            path: blank::path(purpose, url.path()),
            query: blank::query(purpose, url),
            headers: blank::headers(request.headers()),
            body_bytes: match request.body() {
                None => Some(0),
                Some(_) => body.map(|b| b.len() as u64),
            },
            body: body.and_then(|body| blank::body(purpose, body)),
            ..Sent::blank(proxied)
        }
    }

    /// A connection of what isn't HTTP, as it's kept.
    fn to(proxied: bool, method: &str, host: &str, port: u16) -> Sent {
        Sent {
            method: method.to_owned(),
            host: host.to_owned(),
            port: Some(port),
            ..Sent::blank(proxied)
        }
    }

    fn blank(proxied: bool) -> Sent {
        Sent {
            id: 0,
            at: 0,
            purpose: "",
            method: String::new(),
            host: String::new(),
            port: None,
            proxied,
            path: String::new(),
            query: Vec::new(),
            headers: Vec::new(),
            body_bytes: None,
            body: None,
            outcome: Outcome::Waiting,
            status: None,
            answer_bytes: None,
            redirected_to: Vec::new(),
            took_ms: None,
        }
    }
}

impl Purpose {
    /// The one that sorts before all others.
    const FIRST: Purpose = Purpose::Service(Service::Tmdb);

    /// Every purpose, services first in the settings' order.
    pub fn all() -> impl Iterator<Item = Purpose> {
        Service::ALL.into_iter().map(Purpose::Service).chain([
            Purpose::Indexers,
            Purpose::TorrentFiles,
            Purpose::Certificates,
            Purpose::DnsRecords,
            Purpose::Nameserver,
            Purpose::Webhook,
            Purpose::Email,
            Purpose::Vpn,
            Purpose::LeakCheck,
            Purpose::ProxyTest,
            Purpose::Proxy,
            Purpose::Jellyfin,
        ])
    }

    /// The purpose `key` names.
    pub fn of(key: &str) -> Option<Purpose> {
        Purpose::all().find(|purpose| purpose.key() == key)
    }
}
