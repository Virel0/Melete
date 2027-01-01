//! The addresses Melete can want to contact, purpose by purpose, for an admin to choose from:
//! those the code knows (`docs/OUTSIDE-ADDRESSES.md`), and those in the settings. Those a
//! service leads to (a tracker's download link, an identity provider's other hosts) aren't known
//! beforehand; they're listed once they've been refused.

use std::collections::BTreeMap;

use sqlx::SqlitePool;

use super::{WEBHOOK, host, shown};
use crate::config::Config;
use crate::outgoing::Purpose;
use crate::proxy::Service;
use crate::settings;

/// The hosts the code asks for `purpose` by itself.
pub const fn built_in(purpose: Purpose) -> &'static [&'static str] {
    match purpose {
        Purpose::Service(service) => match service {
            Service::Tmdb => &["api.themoviedb.org", "image.tmdb.org"],
            Service::MusicBrainz => &["musicbrainz.org"],
            Service::CoverArt => &["coverartarchive.org", "archive.org", "*.archive.org"],
            Service::Wikimedia => &[
                "www.wikidata.org",
                "commons.wikimedia.org",
                "upload.wikimedia.org",
                "thumb.wikimedia.org",
            ],
            Service::Deezer => &["api.deezer.com", "cdn-images.dzcdn.net", "*.dzcdn.net"],
            Service::Itunes => &["itunes.apple.com", "*.mzstatic.com"],
            Service::OpenLibrary => &[
                "openlibrary.org",
                "covers.openlibrary.org",
                "archive.org",
                "*.archive.org",
            ],
            Service::MangaUpdates => &["api.mangaupdates.com"],
            Service::ListenBrainz => &["api.listenbrainz.org", "labs.api.listenbrainz.org"],
            Service::Lyrics => &["lrclib.net"],
            Service::OpenSubtitles => &["api.opensubtitles.com", crate::opensubtitles::FILES],
            Service::OpenRouter => &["openrouter.ai"],
            Service::Lists => &["caching.graphql.imdb.com", "www.rottentomatoes.com"],
            Service::Models => &[
                "github.com",
                "objects.githubusercontent.com",
                "release-assets.githubusercontent.com",
            ],
            Service::StyledSubtitles
            | Service::Translation
            | Service::Oidc
            | Service::Deluge
            | Service::Seedbox
            | Service::Arr
            | Service::Slskd
            | Service::FlareSolverr => &[],
        },
        Purpose::Indexers => &[
            "apibay.org",
            "nyaa.si",
            "uindex.org",
            "animetosho.org",
            "ebb.la",
            // Whose certificate EBookBay's server shows: it's asked under this name.
            "audiobookbay.lu",
            "archive.org",
        ],
        Purpose::Certificates => &[
            "acme-v02.api.letsencrypt.org",
            "acme-staging-v02.api.letsencrypt.org",
        ],
        Purpose::DnsRecords => &["desec.io"],
        Purpose::Nameserver => &["ns1.desec.io", "ns2.desec.org"],
        Purpose::LeakCheck => &[
            "api.ipify.org",
            "api6.ipify.org",
            "*.dnsleak.am.i.mullvad.net",
        ],
        Purpose::ProxyTest => &["api.ipify.org"],
        // Where the Internet Archive's torrents are kept.
        Purpose::TorrentFiles => &["archive.org", "*.archive.org"],
        Purpose::Webhook | Purpose::Email | Purpose::Vpn | Purpose::Proxy | Purpose::Jellyfin => {
            &[]
        }
    }
}

/// Every host known, as it's shown to admins, and whether something that's set up uses it now.
pub type Known = BTreeMap<(Purpose, String), bool>;

/// The addresses known now: the code's, and those set.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn hosts(pool: &SqlitePool) -> anyhow::Result<Known> {
    let config = settings::load(pool).await?;
    let mut known = Known::new();
    for purpose in Purpose::all() {
        for host in built_in(purpose) {
            known.insert((purpose, (*host).to_owned()), false);
        }
    }
    for (purpose, host) in configured(&config) {
        known.insert((purpose, shown(purpose, &host)), true);
    }
    let feeds: Vec<(String, bool)> = sqlx::query_as("SELECT url, turned_off = 0 FROM indexers")
        .fetch_all(pool)
        .await?;
    for (url, on) in feeds {
        if let Some(host) = host_of(&url) {
            // The links in an indexer's results mostly lead back to it.
            for purpose in [Purpose::Indexers, Purpose::TorrentFiles] {
                *known.entry((purpose, host.clone())).or_default() |= on;
            }
        }
    }
    for (purpose, host) in used(pool, &config).await? {
        known.insert((purpose, host.to_owned()), true);
    }
    Ok(known)
}

/// The host of the webhook set now, if one is.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn webhook(pool: &SqlitePool) -> anyhow::Result<Option<String>> {
    let config = settings::load(pool).await?;
    let webhook = config.alerts.webhook.as_ref();
    Ok(webhook.and_then(|w| host_of(w.url.expose())))
}

fn host_of(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    url.host_str().map(|host| shown(Purpose::Indexers, host))
}

/// The addresses in the settings themselves.
fn configured(config: &Config) -> Vec<(Purpose, String)> {
    let downloads = config.downloads.as_ref();
    let urls = [
        (
            Service::Translation,
            config.translation.as_ref().map(|t| t.url.as_str()),
        ),
        (
            Service::Oidc,
            config.oidc.as_ref().map(|o| o.issuer.as_str()),
        ),
        (
            Service::StyledSubtitles,
            config.styled_subtitles_feed.as_deref(),
        ),
        (
            Service::Slskd,
            config.slskd.as_ref().map(|s| s.url.as_str()),
        ),
        (Service::FlareSolverr, config.flaresolverr.as_deref()),
        (Service::Deluge, downloads.map(|d| d.deluge_url.as_str())),
    ];
    let mut set: Vec<(Purpose, String)> = urls
        .into_iter()
        .filter_map(|(service, url)| Some((Purpose::Service(service), host_of(url?)?)))
        .collect();
    let vpn = config.vpn.as_ref().and_then(|v| host_of(&v.url));
    set.extend(vpn.map(|host| (Purpose::Vpn, host)));
    if config.alerts.webhook.is_some() {
        set.push((Purpose::Webhook, WEBHOOK.to_owned()));
    }
    let named = [
        (
            Purpose::Service(Service::Seedbox),
            downloads.and_then(|d| Some(&d.seedbox.as_ref()?.host)),
        ),
        (
            Purpose::Email,
            config.alerts.email.as_ref().map(|e| &e.host),
        ),
        (Purpose::Proxy, config.proxy.at.as_ref().map(|p| &p.host)),
    ];
    set.extend(
        named
            .into_iter()
            .filter_map(|(purpose, name)| Some((purpose, host(name?)?))),
    );
    set
}

/// Which of the code's own hosts what's turned on uses.
async fn used(pool: &SqlitePool, config: &Config) -> anyhow::Result<Vec<(Purpose, &'static str)>> {
    let lookups = &config.lookups;
    let deezer_covers = config.covers_by_name || settings::deezer_pictures(pool).await?;
    let models = settings::value(pool, crate::local_ai::download::SETTING).await?;
    let services = [
        (Service::Tmdb, config.tmdb_token.is_some()),
        (Service::MusicBrainz, config.musicbrainz),
        (Service::CoverArt, config.musicbrainz),
        (Service::Wikimedia, settings::artist_portraits(pool).await?),
        (Service::Deezer, lookups.deezer || deezer_covers),
        (Service::Itunes, config.covers_by_name),
        (Service::OpenLibrary, lookups.open_library),
        (Service::MangaUpdates, lookups.mangaupdates),
        (
            Service::ListenBrainz,
            config.listenbrainz && config.musicbrainz,
        ),
        (Service::Lyrics, config.lyrics),
        (Service::OpenSubtitles, config.opensubtitles.is_some()),
        (Service::OpenRouter, config.openrouter.is_some()),
        (Service::Models, models.as_deref() == Some("on")),
    ];
    let mut used: Vec<(Purpose, &'static str)> = services
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(service, _)| Purpose::Service(service))
        .flat_map(|purpose| built_in(purpose).iter().map(move |host| (purpose, *host)))
        .collect();
    let lists: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT provider FROM import_lists WHERE enabled = 1")
            .fetch_all(pool)
            .await?;
    let provides = [
        ("imdb", "caching.graphql.imdb.com"),
        ("rottentomatoes", "www.rottentomatoes.com"),
    ];
    for (_, host) in provides
        .into_iter()
        .filter(|(provider, _)| lists.iter().any(|l| l == provider))
    {
        used.push((Purpose::Service(Service::Lists), host));
    }
    let kinds: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT kind FROM indexers WHERE turned_off = 0")
            .fetch_all(pool)
            .await?;
    // Where an indexer leads beside its own address.
    for (kind, purpose, host) in [
        ("ebookbay", Purpose::Indexers, "audiobookbay.lu"),
        ("archive", Purpose::TorrentFiles, "*.archive.org"),
    ] {
        if kinds.iter().any(|k| k == kind) {
            used.push((purpose, host));
        }
    }
    if let Some(acme) = &config.acme {
        let ca = built_in(Purpose::Certificates)
            .iter()
            .find(|host| Some(**host) == host_of(&acme.directory).as_deref());
        used.extend(ca.map(|host| (Purpose::Certificates, *host)));
        if acme.desec_token.is_some() {
            for purpose in [Purpose::DnsRecords, Purpose::Nameserver] {
                used.extend(built_in(purpose).iter().map(|host| (purpose, *host)));
            }
        }
    }
    Ok(used)
}
