//! Melete's settings, from `MELETE_*` environment variables. Each outside service is off
//! unless its variables are set, and secrets are held in [`Secret`], which `Debug` output
//! never shows.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, bail};

use crate::library::{LibraryCategory, LibraryConfig, LibraryKind};
use crate::transcode::Hardware;

mod acme;
mod alerts;
mod libraries;
mod reading;
mod services;
mod tls;

#[cfg(test)]
pub use acme::STAGING;
pub use acme::{Acme, CERT_FILE, Challenge, KEY_FILE, folder as acme_folder};
pub use alerts::*;
use libraries::*;
pub use reading::*;
pub use services::*;
pub use tls::Tls;

pub(crate) const DEFAULT_BIND: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), 8100);

/// Settings read from `MELETE_*` environment variables.
#[derive(Debug)]
pub struct Config {
    /// The address and port the HTTP server listens on (`MELETE_BIND`, default 0.0.0.0:8100).
    pub bind: SocketAddr,
    /// HTTPS served by Melete itself (`MELETE_TLS_*`); none by default.
    pub tls: Option<Tls>,
    /// HTTPS's certificate got by Melete from an ACME CA (`MELETE_ACME_*`); off by default.
    pub acme: Option<Acme>,
    /// Where `melete.db` lives (`MELETE_DATA_DIR`, default `/config`).
    pub data_dir: PathBuf,
    /// One per `MELETE_LIBRARY_<NAME>=<kind>:<path>` variable, sorted by name.
    pub libraries: Vec<LibraryConfig>,
    /// The libraries given a category (`MELETE_LIBRARY_<NAME>=<kind>,<category>:<path>`), by name.
    pub library_categories: Vec<(String, LibraryCategory)>,
    /// TMDB API Read Access Token (`MELETE_TMDB_TOKEN`); metadata is off without it.
    pub tmdb_token: Option<Secret>,
    /// A FlareSolverr (`MELETE_FLARESOLVERR_URL`, e.g. http://flaresolverr:8191), for trackers
    /// behind Cloudflare's browser check (Uindex); those are off without it.
    pub flaresolverr: Option<String>,
    /// FlareSolverr already reaches sites through the VPN (`MELETE_FLARESOLVERR_BEHIND_VPN=on`,
    /// as one sharing the VPN container's network does), so an indexer set to go through the
    /// proxy may use it without being handed the proxy. Off by default.
    pub flaresolverr_behind_vpn: bool,
    /// The address watch party guests reach Melete at (`MELETE_PARTY_URL`), which invite links
    /// begin with; None leaves it to the page that makes one.
    pub party_url: Option<String>,
    /// Matching music to MusicBrainz (`MELETE_MUSICBRAINZ=on`; off by default, as every outside
    /// service is until it's configured).
    pub musicbrainz: bool,
    /// For You from ListenBrainz (`MELETE_LISTENBRAINZ=on`; off by default, and only with
    /// MusicBrainz on, since it goes by MusicBrainz ids).
    pub listenbrainz: bool,
    /// Covers looked up by name on Deezer, then Apple's iTunes, for albums with none of their own
    /// and none from the Cover Art Archive (`MELETE_COVERS_BY_NAME=on`; off by default, since
    /// each album's artist and title leave the server).
    pub covers_by_name: bool,
    /// Finding books, manga and music to request on Open Library, MangaUpdates and Deezer.
    pub lookups: Lookups,
    /// The styled subtitles feed's address (`MELETE_STYLED_SUBTITLES_FEED`; https only, none by
    /// default, so nothing is asked until an admin enters one). Read where it's used, as it can
    /// change while running; kept here for Settings to say whether it's on.
    pub styled_subtitles_feed: Option<String>,
    /// Melete's own models, run on the server (`MELETE_LOCAL_AI=on`; off by default, and only
    /// does anything in a build with the `local-ai` feature).
    pub local_ai: bool,
    /// Synced lyrics for imported albums from LRCLIB (`MELETE_LYRICS=lrclib`; off by default,
    /// since each track's title, artist, album and length leave the server).
    pub lyrics: bool,
    /// Once a requested song is in, its album is wanted too, after other work
    /// (`MELETE_SONG_ALBUMS=on`; off by default).
    pub song_albums: bool,
    /// Mixing into the next track like a DJ, with music split into its parts
    /// (`MELETE_AUTO_DJ=on`; off by default).
    pub auto_dj: bool,
    /// Downloading titles' trailers (`MELETE_TRAILER_DOWNLOADS=on`; off by default).
    pub trailer_downloads: bool,
    /// The folder of jobs shared with the trailer downloader (`MELETE_TRAILER_JOBS`); no
    /// trailers are downloaded unless it's set. The videos are kept under `data_dir`.
    pub trailer_jobs: Option<PathBuf>,
    /// Looking for episodes' intros and credits (`MELETE_INTRO_DETECTION=on`; off by default,
    /// as the first run decodes part of every episode).
    pub intro_detection: bool,
    /// Making seek-bar previews (`MELETE_TRICKPLAY=on`; off by default, as the first run reads
    /// every video once).
    pub trickplay: bool,
    /// Letting devices ask for offline copies (`MELETE_OFFLINE_COPIES=on`; off by default, as
    /// copies take room in the transcode folder).
    pub offline_copies: bool,
    /// Trending and similar titles from TMDB (`MELETE_DISCOVERY=on`; off by default).
    pub discovery: bool,
    /// The language TMDB's titles, summaries, episode names and logos are kept in
    /// (`MELETE_METADATA_LANGUAGE`, such as `fr-FR`; `en-US` by default), English filling what
    /// it hasn't translated.
    pub metadata_language: String,
    /// Splitting music into its parts: where the parts are kept (`MELETE_STEMS_DIR`) and
    /// the folder of jobs shared with the separator (`MELETE_STEMS_JOBS`); off unless both are set.
    pub stems: Option<Stems>,
    /// Which parts of Melete each way of reaching it opens (`MELETE_WAYS_IN`), and the
    /// reverse proxies trusted to say who their clients are (`MELETE_TRUSTED_PROXIES`).
    pub ways_in: crate::ways_in::WaysIn,
    /// The ffprobe binary (`MELETE_FFPROBE`); defaults to the one jellyfin-ffmpeg installs.
    pub ffprobe: PathBuf,
    /// The ffmpeg binary (`MELETE_FFMPEG`), likewise.
    pub ffmpeg: PathBuf,
    /// `MELETE_HWACCEL`: `nvenc` for an NVIDIA GPU, `vaapi` for an Intel or AMD one, `none`
    /// (default) for the CPU.
    pub hwaccel: Hardware,
    /// Where transcoded segments go (`MELETE_TRANSCODE_DIR`, default `/transcode`).
    pub transcode_dir: PathBuf,
    /// Transcodes running at once (`MELETE_MAX_TRANSCODES`, default 4).
    pub max_transcodes: usize,
    /// Whether that number was set. When it wasn't, fewer run on a small computer's processor
    /// (`machine::conversions`).
    pub transcodes_chosen: bool,
    /// Downloading (`MELETE_DOWNLOADS=on`; off by default): where Deluge is.
    pub downloads: Option<Downloads>,
    /// Soulseek through slskd (`MELETE_SLSKD_URL`; off when empty).
    pub slskd: Option<Slskd>,
    /// Translating lyrics through LibreTranslate (`MELETE_LIBRETRANSLATE_URL`; off when empty).
    pub translation: Option<Translation>,
    /// Lyrics' pronunciation in Latin letters (`MELETE_LYRICS_ROMANISATION=on`; off by default).
    pub romanisation: bool,
    /// Music titles' and names' readings in Latin letters and English.
    pub titles: Titles,
    /// Signing in through an outside identity provider (`MELETE_OIDC_*`; off unless set).
    pub oidc: Option<Oidc>,
    /// AI features through OpenRouter (`MELETE_OPENROUTER_KEY`; off unless set).
    pub openrouter: Option<OpenRouter>,
    /// Subtitles fetched from OpenSubtitles (`MELETE_OPENSUBTITLES_KEY`; off unless set).
    pub opensubtitles: Option<OpenSubtitles>,
    /// The proxy and the services sent through it (`MELETE_PROXY_*`); none by default.
    pub proxy: crate::proxy::Setup,
    /// Gluetun's control server (`MELETE_VPN_URL`, `MELETE_VPN_KEY`); none by default.
    pub vpn: Option<crate::gluetun::Settings>,
    /// Telling admins what needs them, by webhook or email (`MELETE_ALERT_*`, `MELETE_SMTP_*`);
    /// neither by default.
    pub alerts: Alerts,
    /// Melete's own WireGuard tunnel (`MELETE_TUNNEL_PORT`, `MELETE_TUNNEL_ENDPOINT`,
    /// `MELETE_TUNNEL_NET`); off unless the port is set.
    pub tunnel: Option<crate::tunnel::Settings>,
}

/// A value kept out of `Debug` output, so logging the config cannot leak it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The value itself. Never log it, put it in a response or an error.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// A secret holding a value an outside service gave, such as a login token.
    pub fn new(value: &str) -> Self {
        Secret(value.into())
    }

    /// A secret holding `value`, for tests.
    #[cfg(test)]
    pub fn for_tests(value: &str) -> Self {
        Secret(value.into())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Config {
    /// Where the database is (`MELETE_DATA_DIR`), all that's needed before the rest of the
    /// settings can be read, some of them being in it.
    pub fn data_dir_from_env() -> PathBuf {
        std::env::var("MELETE_DATA_DIR").map_or_else(|_| PathBuf::from("/config"), PathBuf::from)
    }

    /// The configuration with `lookup`'s settings (the environment's, or with what the web UI
    /// set where it's silent: `settings::lookup`) and the environment's libraries.
    pub fn from_env_and(lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let mut config = Self::from_lookup(lookup)?;
        let libraries = parse_library_vars(
            std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
        )?;
        config.library_categories = libraries
            .iter()
            .filter_map(|(library, category)| Some((library.name.clone(), (*category)?)))
            .collect();
        config.libraries = libraries.into_iter().map(|(library, _)| library).collect();
        Ok(config)
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let bind = bind(&get)?;
        let data_dir =
            get("MELETE_DATA_DIR").map_or_else(|| PathBuf::from("/config"), PathBuf::from);
        let tmdb_token = get("MELETE_TMDB_TOKEN")
            .filter(|token| !token.is_empty())
            .map(Secret);
        let slskd = slskd(&get)?;
        let translation = translation(&get)?;
        let musicbrainz = switch(&get, "MELETE_MUSICBRAINZ")?;
        let listenbrainz = switch(&get, "MELETE_LISTENBRAINZ")?;
        let lyrics = match get("MELETE_LYRICS").as_deref() {
            None | Some("" | "off") => false,
            Some("lrclib") => true,
            Some(other) => anyhow::bail!("MELETE_LYRICS={other:?} should be lrclib or off"),
        };
        let ways_in = ways_in(&get)?;
        let stems = stems(&get)?;
        let auto_dj = switch(&get, "MELETE_AUTO_DJ")?;
        let trailer_downloads = switch(&get, "MELETE_TRAILER_DOWNLOADS")?;
        let trailer_jobs = get("MELETE_TRAILER_JOBS")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let intro_detection = switch(&get, "MELETE_INTRO_DETECTION")?;
        let discovery = switch(&get, "MELETE_DISCOVERY")?;
        let metadata_language = metadata_language(&get)?;
        check_scan_schedule(&get)?;
        // Watching the folders: read where it's used (`settings`), as it can change while
        // running, and checked here.
        switch(&get, "MELETE_SCAN_WATCH")?;
        // AI picks: read where they're made (`ai_picks`), as they can change while running.
        switch(&get, "MELETE_AI_PICKS")?;
        // Converted high frame rates: read where movies are decided on (`search`).
        switch(&get, crate::search::frame_rate::ALLOW_SETTING)?;
        check_ratings_country(&get)?;
        check_discovery_posters(&get)?;
        check_read_later(&get)?;
        let trickplay = switch(&get, "MELETE_TRICKPLAY")?;
        check_trickplay_width(&get)?;
        let offline_copies = switch(&get, "MELETE_OFFLINE_COPIES")?;
        let song_albums = switch(&get, "MELETE_SONG_ALBUMS")?;
        let ffprobe = get("MELETE_FFPROBE").map_or_else(
            || PathBuf::from("/usr/lib/jellyfin-ffmpeg/ffprobe"),
            PathBuf::from,
        );
        let ffmpeg = get("MELETE_FFMPEG").map_or_else(
            || PathBuf::from("/usr/lib/jellyfin-ffmpeg/ffmpeg"),
            PathBuf::from,
        );
        let hwaccel = hwaccel(&get)?;
        let transcode_dir =
            get("MELETE_TRANSCODE_DIR").map_or_else(|| PathBuf::from("/transcode"), PathBuf::from);
        let downloads = downloads(&get)?;
        let oidc = oidc(&get)?;
        let openrouter = openrouter(&get)?;
        let (acme, tls) = acme::with_tls(&get, &data_dir)?;
        Ok(Self {
            bind,
            tls,
            acme,
            data_dir,
            libraries: Vec::new(),
            library_categories: Vec::new(),
            tmdb_token,
            flaresolverr: flaresolverr(&get)?,
            flaresolverr_behind_vpn: switch(&get, "MELETE_FLARESOLVERR_BEHIND_VPN")?,
            party_url: party_url(&get)?,
            musicbrainz,
            listenbrainz,
            covers_by_name: switch(&get, "MELETE_COVERS_BY_NAME")?,
            lookups: lookups(&get)?,
            styled_subtitles_feed: styled_subtitles_feed(&get)?,
            local_ai: switch(&get, "MELETE_LOCAL_AI")?,
            lyrics,
            song_albums,
            auto_dj,
            trailer_downloads,
            trailer_jobs,
            intro_detection,
            trickplay,
            offline_copies,
            discovery,
            metadata_language,
            stems,
            ways_in,
            ffprobe,
            ffmpeg,
            hwaccel,
            transcode_dir,
            max_transcodes: max_transcodes(&get)?,
            transcodes_chosen: get("MELETE_MAX_TRANSCODES").is_some(),
            downloads,
            slskd,
            translation,
            romanisation: switch(&get, "MELETE_LYRICS_ROMANISATION")?,
            titles: titles(&get)?,
            oidc,
            openrouter,
            opensubtitles: opensubtitles(&get)?,
            proxy: crate::proxy::Setup::from_lookup(&get)?,
            vpn: crate::gluetun::Settings::from_lookup(&get)?,
            alerts: alerts::alerts(&get)?,
            tunnel: crate::tunnel::Settings::from_lookup(&get)?,
        })
    }
}

/// The address to listen on (`MELETE_BIND`), all interfaces on port 8100 by default.
fn bind(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<SocketAddr> {
    Ok(match get("MELETE_BIND") {
        Some(value) => value.parse().with_context(|| {
            format!("MELETE_BIND={value:?} is not an address like 0.0.0.0:8100")
        })?,
        None => DEFAULT_BIND,
    })
}

/// Where books, manga and music to request are found. Each is read where it's used, as it can change
/// while running; kept here for Settings to say whether it's on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lookups {
    /// Open Library (`MELETE_OPEN_LIBRARY=on`; off by default, since the words searched for
    /// leave the server).
    pub open_library: bool,
    /// MangaUpdates (`MELETE_MANGAUPDATES=on`; off by default, for the same reason).
    pub mangaupdates: bool,
    /// Deezer, for music (`MELETE_DEEZER_SEARCH=on`; off by default, for the same reason).
    pub deezer: bool,
}

fn lookups(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Lookups> {
    switch(get, "MELETE_DEEZER_PICTURES")?;
    switch(get, "MELETE_OPEN_LIBRARY_SERIES")?;
    Ok(Lookups {
        open_library: switch(get, "MELETE_OPEN_LIBRARY")?,
        mangaupdates: switch(get, "MELETE_MANGAUPDATES")?,
        deezer: switch(get, "MELETE_DEEZER_SEARCH")?,
    })
}

/// Music titles' and names' readings and English, each read where it's used through its
/// switch here; kept for Settings to say whether it's on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Titles {
    /// Readings in Latin letters (`MELETE_TITLE_READINGS=on`; off by default).
    pub readings: bool,
    /// English through LibreTranslate (`MELETE_TITLE_TRANSLATION=on`; off by default, and only
    /// with LibreTranslate set up).
    pub translation: bool,
}

fn titles(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Titles> {
    Ok(Titles {
        readings: switch(get, "MELETE_TITLE_READINGS")?,
        translation: switch(get, "MELETE_TITLE_TRANSLATION")?,
    })
}

/// A setting that is on or off: off when unset or empty, refused when it's anything else.
fn switch(get: &impl Fn(&str) -> Option<String>, key: &str) -> anyhow::Result<bool> {
    Ok(match get(key).as_deref() {
        None | Some("" | "off") => false,
        Some("on") => true,
        Some(other) => anyhow::bail!("{key}={other:?} should be on or off"),
    })
}

/// Switches read where they're used (`settings`), as they can change while running: covers of
/// music not in the library, artists' portraits, and comparing Pieria with ffprobe.
fn check_read_later(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<()> {
    switch(get, "MELETE_SEARCH_COVERS")?;
    switch(get, "MELETE_ARTIST_PORTRAITS")?;
    switch(get, "MELETE_PIERIA_CHECK")?;
    Ok(())
}

/// The ways in (`MELETE_WAYS_IN`) and the proxies trusted to name their clients.
fn ways_in(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<crate::ways_in::WaysIn> {
    let ways = match get("MELETE_WAYS_IN").filter(|v| !v.trim().is_empty()) {
        Some(text) => Some(
            crate::ways_in::parse_ways(&text)
                .map_err(|why| anyhow::anyhow!("MELETE_WAYS_IN: {why}"))?,
        ),
        None => None,
    };
    let proxies = crate::ways_in::parse_nets(&get("MELETE_TRUSTED_PROXIES").unwrap_or_default())
        .map_err(|why| anyhow::anyhow!("MELETE_TRUSTED_PROXIES: {why}"))?;
    Ok(crate::ways_in::WaysIn { ways, proxies })
}

/// The stem separator's two folders: both or neither.
fn stems(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Option<Stems>> {
    Ok(
        match (
            get("MELETE_STEMS_DIR").filter(|v| !v.is_empty()),
            get("MELETE_STEMS_JOBS").filter(|v| !v.is_empty()),
        ) {
            (Some(dir), Some(jobs)) => Some(Stems {
                dir: PathBuf::from(dir),
                jobs: PathBuf::from(jobs),
            }),
            (None, None) => None,
            _ => bail!("MELETE_STEMS_DIR and MELETE_STEMS_JOBS go together: set both, or neither"),
        },
    )
}

/// What transcodes run on (`MELETE_HWACCEL`), the CPU by default.
fn hwaccel(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Hardware> {
    Ok(match get("MELETE_HWACCEL") {
        Some(value) => Hardware::parse(&value)
            .with_context(|| format!("MELETE_HWACCEL={value:?} should be nvenc, vaapi or none"))?,
        None => Hardware::Software,
    })
}

/// How many transcodes may run at once (`MELETE_MAX_TRANSCODES`): 1 to 32, 4 by default.
fn max_transcodes(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<usize> {
    Ok(match get("MELETE_MAX_TRANSCODES") {
        Some(value) => value
            .parse()
            .ok()
            .filter(|n| (1..=32).contains(n))
            .with_context(|| format!("MELETE_MAX_TRANSCODES={value:?} should be 1 to 32"))?,
        None => 4,
    })
}

#[cfg(test)]
mod tests;
