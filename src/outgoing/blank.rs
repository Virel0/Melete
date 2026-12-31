//! What may be kept of a request. Nothing is kept because it doesn't look like a secret: a part
//! is kept only when it's known to be harmless (a parameter by its name, a path of a public API
//! that takes no key in it, a body of a service whose key goes in a header), and left out
//! otherwise.

use reqwest::Url;
use reqwest::header::HeaderMap;

use super::{Named, Purpose};
use crate::proxy::Service;

/// Stands for what was left out.
const LEFT_OUT: &str = "…";

/// Parameters whose values are words searched for, ids of public works, and how to answer.
#[rustfmt::skip]
const PARAMETERS: &[&str] = &[
    "action", "album", "album_name", "append_to_response", "artist", "artist_name", "c", "cat",
    "count", "country", "cursor", "default", "duration", "entity", "ep", "episode_number",
    "extended", "external_source", "f", "fields", "first_air_date_year", "fmt", "format", "formatversion",
    "genre", "ids", "iiextmetadatafilter", "iiprop", "iiurlwidth", "imdb_id", "imdbid", "inc",
    "include_adult", "include_image_language", "index", "language", "languages", "limit", "media",
    "moviebytesize", "moviehash", "offset", "order", "order_by", "page", "parent_imdb_id",
    "parent_tmdb_id", "primary_release_year", "prop", "props", "q", "query", "region", "search",
    "season", "season_number", "show", "sort", "sort_by", "t", "term", "titles", "tmdb_id", "tmdbid",
    "track_name", "tvdbid", "type", "year",
];

/// Names keys go by: the name says a key was sent, its value is left out.
const KEYS: &[&str] = &[
    "api_key",
    "api-key",
    "apikey",
    "auth",
    "authkey",
    "key",
    "pass",
    "passkey",
    "password",
    "r",
    "rsskey",
    "secret",
    "sig",
    "signature",
    "token",
];

/// Headers that say how to answer. Any other is kept by name alone.
const HEADERS: &[&str] = &[
    "accept",
    "accept-language",
    "content-type",
    "range",
    "user-agent",
];

/// The most of a body kept, in characters.
const BODY: usize = 4_000;

/// How much of a path may be kept.
enum Paths {
    /// A public API's, which takes no key there.
    Whole,
    /// An address someone entered or was given: its plain words only.
    Words,
    /// One that can be a key as a whole.
    None,
}

fn paths(purpose: Purpose) -> Paths {
    match purpose {
        Purpose::Service(service) => match service {
            Service::Tmdb
            | Service::MusicBrainz
            | Service::CoverArt
            | Service::Wikimedia
            | Service::Deezer
            | Service::Itunes
            | Service::OpenLibrary
            | Service::MangaUpdates
            | Service::ListenBrainz
            | Service::Lyrics
            | Service::OpenRouter
            | Service::Lists
            | Service::Models => Paths::Whole,
            Service::OpenSubtitles
            | Service::Translation
            | Service::Deluge
            | Service::Seedbox
            | Service::Arr
            | Service::FlareSolverr => Paths::Words,
            // slskd's hold the names of the people on Soulseek it downloads from.
            Service::StyledSubtitles | Service::Oidc | Service::Slskd => Paths::None,
        },
        Purpose::Indexers
        | Purpose::Certificates
        | Purpose::DnsRecords
        | Purpose::Nameserver
        | Purpose::Vpn
        | Purpose::ProxyTest
        | Purpose::Proxy
        | Purpose::LeakCheck
        | Purpose::Jellyfin => Paths::Words,
        Purpose::TorrentFiles | Purpose::Webhook | Purpose::Email => Paths::None,
    }
}

/// The path, with `…` for what was left out.
pub(super) fn path(purpose: Purpose, path: &str) -> String {
    match paths(purpose) {
        Paths::Whole => path.to_owned(),
        Paths::Words => path
            .split('/')
            .map(|part| if plain(part) { part } else { LEFT_OUT })
            .collect::<Vec<_>>()
            .join("/"),
        Paths::None if matches!(path, "" | "/") => path.to_owned(),
        Paths::None => format!("/{LEFT_OUT}"),
    }
}

/// Whether a path's part is a word or a short number, as an API's own names are; a key is
/// longer, or letters and digits mixed.
fn plain(part: &str) -> bool {
    let known = part
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let digits = part.chars().filter(char::is_ascii_digit).count();
    let limit = match digits {
        0 => 24,
        _ if digits == part.len() => 7,
        _ => 8,
    };
    known && part.len() <= limit
}

/// The host; an alert's webhook can be told apart by its host alone, so that's left out.
pub(super) fn host(purpose: Purpose, host: &str) -> String {
    match purpose {
        Purpose::Webhook => LEFT_OUT.to_owned(),
        _ => host.to_owned(),
    }
}

/// The parameters. A value is kept when its name is known to hold no secret, and a name when
/// it's known at all: an address may have a key where the name goes. Nothing is known of the
/// parameters in an address that can be a key as a whole.
pub(super) fn query(purpose: Purpose, url: &Url) -> Vec<Named> {
    let ours = !matches!(paths(purpose), Paths::None);
    url.query_pairs()
        .map(|(name, value)| {
            let lower = name.to_ascii_lowercase();
            let harmless = ours && PARAMETERS.contains(&lower.as_str());
            let known = harmless || (ours && KEYS.contains(&lower.as_str()));
            Named {
                value: harmless.then(|| value.into_owned()),
                name: if known {
                    name.into_owned()
                } else {
                    LEFT_OUT.to_owned()
                },
            }
        })
        .collect()
}

/// The headers set for this request, as [`query`] does.
pub(super) fn headers(headers: &HeaderMap) -> Vec<Named> {
    headers
        .iter()
        .map(|(name, value)| Named {
            name: name.to_string(),
            value: HEADERS
                .contains(&name.as_str())
                .then(|| value.to_str().ok().map(str::to_owned))
                .flatten(),
        })
        .collect()
}

/// A JSON body as text, for services whose key goes elsewhere: a line to translate, words
/// searched for, an alert's words. None for any other; not what's asked of an AI or of
/// ListenBrainz either, which can say what someone watched or listened to.
pub(super) fn body(purpose: Purpose, body: &[u8]) -> Option<String> {
    let shown = matches!(
        purpose,
        Purpose::Webhook
            | Purpose::Service(Service::Translation | Service::MangaUpdates | Service::Lists)
    );
    if !shown {
        return None;
    }
    let mut value: serde_json::Value = serde_json::from_slice(body).ok()?;
    without_keys(&mut value);
    let text = value.to_string();
    Some(match text.char_indices().nth(BODY) {
        None => text,
        Some((end, _)) => format!("{}{LEFT_OUT}", &text[..end]),
    })
}

/// Leaves out the values whose names say they're a key (LibreTranslate's `api_key`).
fn without_keys(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            for (name, field) in fields {
                let name = name.to_ascii_lowercase();
                let secret = ["key", "token", "password", "secret", "auth"]
                    .iter()
                    .any(|word| name.contains(word));
                if secret {
                    *field = LEFT_OUT.into();
                } else {
                    without_keys(field);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(without_keys),
        _ => {}
    }
}
