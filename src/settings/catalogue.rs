//! Every outside service the web UI can set up, with its settings and how each is entered.

use super::*;

mod ai;
mod alerts;
mod books;
mod certificates;
mod deluge;
mod features;
mod make_room;
mod musicbrainz;
mod party;
mod proxy;
mod reach;
mod titles;
mod trailers;
mod vpn;

/// How a setting is entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Text,
    /// Written once, never shown again.
    Secret,
    Number,
    /// On or off; `on` is the value that means on (lyrics' is "lrclib").
    Toggle {
        on: &'static str,
    },
    /// One of a list; the first is the default.
    Choice {
        options: &'static [Choice],
    },
}

/// One value a setting picked from a list may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Choice {
    /// What's stored.
    pub value: &'static str,
    /// What the web UI calls it.
    pub label: &'static str,
}

impl Choice {
    /// A value and what it's called.
    pub const fn new(value: &'static str, label: &'static str) -> Choice {
        Choice { value, label }
    }
}

/// One setting of an outside service, as the web UI shows it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Field {
    /// The environment variable it stands for.
    pub name: &'static str,
    /// What the web UI calls it.
    pub label: &'static str,
    /// A line on what to enter.
    pub hint: &'static str,
    /// How it's entered.
    pub input: Input,
    /// For a secret, the settings of its service that can't be kept without it, by name.
    /// Removing it clears them too when they're set and the rest wouldn't hold together with
    /// them, so a service can be turned off by removing its key alone.
    #[serde(skip)]
    pub needing_it: &'static [&'static str],
    /// The value it takes when it's set nowhere, when that isn't empty or off: a switch that's
    /// on by default.
    #[serde(skip)]
    pub default: Option<&'static str>,
}

impl Field {
    /// This setting, with `names` cleared with it when it's removed and they can't be kept
    /// without it.
    pub(super) const fn needed_by(self, names: &'static [&'static str]) -> Field {
        Field {
            needing_it: names,
            ..self
        }
    }

    /// This setting, taking `value` when it's set nowhere.
    pub(super) const fn defaulting_to(self, value: &'static str) -> Field {
        Field {
            default: Some(value),
            ..self
        }
    }
}

/// The group a service is listed in, by what it's for, as the web UI names it. The order here
/// is the order the groups are listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Group {
    Metadata,
    Lyrics,
    Downloading,
    #[serde(rename = "Sign-in")]
    SignIn,
    Alerts,
    #[serde(rename = "Watch parties")]
    WatchParties,
    #[serde(rename = "AI")]
    Ai,
    Library,
    Playback,
    Music,
}

/// The admin page a service is set up on: Outside services for what talks to something
/// outside the server, Features for Melete's own features, which talk to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Services,
    Features,
}

impl Group {
    /// The page its services are on.
    pub const fn page(self) -> Page {
        match self {
            Group::Library | Group::Playback | Group::Music => Page::Features,
            _ => Page::Services,
        }
    }
}

/// One outside service, or one of Melete's own features, and its settings.
#[derive(Debug, Clone, Copy)]
pub struct Service {
    /// The service's id in the API, e.g. "tmdb".
    pub key: &'static str,
    /// What the web UI calls it.
    pub name: &'static str,
    /// The group it's listed in, which says the page it's on.
    pub group: Group,
    /// A few words on what it's for, for its line in the list.
    pub purpose: &'static str,
    /// What it's for, and what leaves the server when it's on.
    pub about: &'static str,
    /// Its settings, in the order they're shown.
    pub fields: &'static [Field],
}

pub(super) const fn field(
    name: &'static str,
    label: &'static str,
    hint: &'static str,
    input: Input,
) -> Field {
    Field {
        name,
        label,
        hint,
        input,
        needing_it: &[],
        default: None,
    }
}

/// What can be set up from the web UI. Paths, libraries, the address Melete listens on and the
/// ways in stay in the environment: they're the container's, and a wrong one from the UI could
/// lock everyone out.
pub const SERVICES: &[Service] = &[
    Service {
        key: "tmdb",
        name: "TMDB",
        group: Group::Metadata,
        purpose: "Titles, posters and episode lists",
        about: "Titles, posters, episode lists and content ratings for movies and series. Titles to look up leave the server, and the language chosen for them.",
        fields: &[
            field(
                "MELETE_TMDB_TOKEN",
                "API Read Access Token",
                "From your TMDB account's API settings (the long token, not the API key).",
                Input::Secret,
            ),
            field(
                "MELETE_METADATA_LANGUAGE",
                "Language",
                "Titles, summaries, episode names and logos in this language, such as fr-FR or es-ES; English (en-US) when empty. What TMDB hasn't translated comes in English. Changing it fetches every title again at the next metadata run.",
                Input::Text,
            ),
            field(
                crate::ratings::COUNTRY_SETTING,
                "Age ratings from",
                "Users with a highest rating see a title by this country's rating for it, the United States' when it has none, and don't see it with neither. A change counts at once, with nothing fetched again.",
                Input::Choice {
                    options: crate::ratings::COUNTRIES,
                },
            ),
        ],
    },
    musicbrainz::MUSICBRAINZ,
    musicbrainz::DEEZER_SEARCH,
    musicbrainz::ALBUM_COVERS,
    books::OPEN_LIBRARY,
    books::MANGAUPDATES,
    Service {
        key: "lyrics",
        name: "Lyrics (LRCLIB)",
        group: Group::Lyrics,
        purpose: "Synced lyrics for music",
        about: "Synced lyrics for imported music, and lyrics for the apps of tracks that have none of their own. The title, artist, album and length of each track looked up leave the server, once per track.",
        fields: &[field(
            "MELETE_LYRICS",
            "Fetch synced lyrics",
            "From lrclib.net: as .lrc files beside imported tracks, and kept in Melete for the rest.",
            Input::Toggle { on: "lrclib" },
        )],
    },
    Service {
        key: "translation",
        name: "Lyrics translation (LibreTranslate)",
        group: Group::Lyrics,
        purpose: "Translating lyrics",
        about: "Translating lyrics into the language an app asks for. The lines of each song translated leave the server, to the LibreTranslate set here; run one yourself to keep them in the household.",
        fields: &[
            field(
                "MELETE_LIBRETRANSLATE_URL",
                "LibreTranslate's address",
                "As Melete reaches it, e.g. http://libretranslate:5000.",
                Input::Text,
            ),
            field(
                "MELETE_LIBRETRANSLATE_API_KEY",
                "API key",
                "Only for a server that wants one.",
                Input::Secret,
            ),
        ],
    },
    Service {
        key: "romanisation",
        name: "Lyrics pronunciation",
        group: Group::Lyrics,
        purpose: "Lyrics' pronunciation in Latin letters",
        about: "Lyrics in Japanese, Korean or Cyrillic shown with their pronunciation in Latin letters, beside the line and its translation, for apps that ask. Worked out on the server; nothing leaves it.",
        fields: &[field(
            "MELETE_LYRICS_ROMANISATION",
            "Show lyrics' pronunciation",
            "Japanese in Hepburn (kanji read in context with a built-in dictionary), Korean in the Revised Romanization, Cyrillic letter by letter.",
            Input::Toggle { on: "on" },
        )],
    },
    titles::TITLE_TRANSLATION,
    titles::TITLE_READINGS,
    Service {
        key: "slskd",
        name: "Soulseek (slskd)",
        group: Group::Downloading,
        purpose: "Album and song searches on Soulseek",
        about: "Album and song searches on Soulseek, through slskd running beside Melete. Search words go to the Soulseek network under slskd's account.",
        fields: &[
            field(
                "MELETE_SLSKD_URL",
                "slskd's address",
                "As Melete reaches it, e.g. http://slskd:5030.",
                Input::Text,
            ),
            field(
                "MELETE_SLSKD_API_KEY",
                "API key",
                "One of the keys in slskd's web.authentication.api_keys, with the ReadWrite role and no more.",
                Input::Secret,
            )
            .needed_by(&["MELETE_SLSKD_URL"]),
            field(
                "MELETE_SLSKD_DOWNLOADS",
                "Its downloads folder, as Melete sees it",
                "Where slskd's finished downloads are mounted in Melete's container; they stay there until this is set.",
                Input::Text,
            ),
        ],
    },
    deluge::DELUGE,
    Service {
        key: "seedbox",
        name: "Download server (SFTP)",
        group: Group::Downloading,
        purpose: "Copying finished torrents home",
        about: "Copying finished torrents home from the download server. Without it, downloads are followed but stay on the download server. Find download folders reads the saved Deluge folder settings and checks candidate directories on the pinned SFTP server. Review the mapping before saving. If the operator explicitly approves this exact account and folder with MELETE_SEEDBOX_AGENT and enables previews, Melete installs a Rust helper over SSH when services start or reload. The host sees the approved folder and, during eligible playback, the chosen path, size, offsets and public piece hashes. Test never installs it.",
        fields: &[
            field(
                "MELETE_SEEDBOX_HOST",
                "Host",
                "With a hosted download server, copy the SFTP host:port from the service list and choose Split host and port. Never paste a dashboard login link. For a private network, use the host or IP reachable from Melete.",
                Input::Text,
            ),
            field(
                "MELETE_SEEDBOX_PORT",
                "Port",
                "22 unless your provider says otherwise.",
                Input::Number,
            ),
            field("MELETE_SEEDBOX_USER", "User", "", Input::Text),
            field("MELETE_SEEDBOX_PASSWORD", "Password", "", Input::Secret).needed_by(&[
                "MELETE_SEEDBOX_HOST",
                "MELETE_SEEDBOX_USER",
                "MELETE_SEEDBOX_HOST_KEY",
                "MELETE_SEEDBOX_PATHS",
            ]),
            field(
                "MELETE_SEEDBOX_HOST_KEY",
                "Host key",
                "The server's key fingerprint (SHA256:…); `melete seedbox host-key <host> <port>` shows it. Check it with your provider.",
                Input::Text,
            ),
            field(
                "MELETE_SEEDBOX_PATHS",
                "Folders",
                "<Deluge's folder for finished torrents>=<the same folder over SFTP>, e.g. /home/user/Completed=/Completed.",
                Input::Text,
            ),
        ],
    },
    Service {
        key: "flaresolverr",
        name: "FlareSolverr",
        group: Group::Downloading,
        purpose: "Trackers behind Cloudflare's check",
        about: "Reaching trackers behind Cloudflare's browser check (Uindex), through FlareSolverr or a solver that copies its API, such as Byparr. The Test checks the solver answers and fetches no page, so whether it gets past a check shows on the first search through it.",
        fields: &[
            field(
                "MELETE_FLARESOLVERR_URL",
                "FlareSolverr's address",
                "e.g. http://flaresolverr:8191.",
                Input::Text,
            ),
            field(
                "MELETE_FLARESOLVERR_BEHIND_VPN",
                "Already behind the VPN",
                "On when FlareSolverr shares the VPN container's network, so indexers going through the proxy can use it. Indexers that need FlareSolverr are best left off the proxy: Cloudflare checks VPN addresses much harder.",
                Input::Toggle { on: "on" },
            ),
        ],
    },
    proxy::PROXY,
    vpn::VPN,
    trailers::TRAILERS,
    Service {
        key: "oidc",
        name: "Sign-in through an identity provider (OIDC)",
        group: Group::SignIn,
        purpose: "Signing in through your own account provider",
        about: "Signing in through your own account provider (Authentik, Authelia, Keycloak and the like) with OpenID Connect. Each user links their account under Settings first. Only Melete's client id and secret and the sign-in's code go to the provider, and only an opaque id for the user comes back.",
        fields: &[
            field(
                "MELETE_OIDC_ISSUER",
                "Issuer",
                "Exactly as the provider names itself, e.g. https://auth.example/application/o/melete/. Must be https.",
                Input::Text,
            ),
            field(
                "MELETE_OIDC_CLIENT_ID",
                "Client id",
                "From registering Melete with the provider, as a confidential client.",
                Input::Text,
            ),
            field(
                "MELETE_OIDC_CLIENT_SECRET",
                "Client secret",
                "",
                Input::Secret,
            )
            .needed_by(&[
                "MELETE_OIDC_ISSUER",
                "MELETE_OIDC_CLIENT_ID",
                "MELETE_OIDC_REDIRECT_URL",
            ]),
            field(
                "MELETE_OIDC_REDIRECT_URL",
                "Callback address",
                "Melete's address as browsers reach it, then /api/v1/auth/oidc/callback; register the same with the provider.",
                Input::Text,
            ),
            field(
                "MELETE_OIDC_APP_RETURNS",
                "Where apps return to",
                "The addresses apps signing in through the provider return to, each exactly as the app sends it (e.g. com.example.app:/signed-in), separated by spaces. Empty: apps can't sign in through it, except to a port on the device itself (http://127.0.0.1:… or http://[::1]:…), which is always allowed and needs no listing.",
                Input::Text,
            ),
            field(
                "MELETE_OIDC_NAME",
                "Name on the sign-in button",
                "e.g. Authentik. The issuer's host if left empty.",
                Input::Text,
            ),
        ],
    },
    ai::OPENROUTER,
    features::AUTO_DJ,
    Service {
        key: "discovery",
        name: "Trending and similar titles",
        group: Group::Metadata,
        purpose: "Trending rows and titles like one",
        about: "Rows of what's trending on TMDB and of titles like one being looked at, and the films of a franchise that aren't in the library, each marked playable, requested or available to request. Only which chart (today's or this week's), a title's TMDB id or a collection's TMDB id leaves the server, never anything about the household.",
        fields: &[
            field(
                "MELETE_DISCOVERY",
                "Show trending and similar titles",
                "",
                Input::Toggle { on: "on" },
            ),
            field(
                "MELETE_DISCOVERY_POSTERS",
                "Show posters of titles not in the library",
                "Fetched once by the server from TMDB's image server, which sees the poster's file name and the server's address, and cached: only those a list showed, at one size, for 30 days, 2000 at most.",
                Input::Toggle { on: "on" },
            ),
        ],
    },
    features::SCANS,
    make_room::MAKE_ROOM,
    features::LOCAL_AI,
    features::INTRO_DETECTION,
    features::TRANSCODING,
    features::TRICKPLAY,
    features::OFFLINE_COPIES,
    Service {
        key: "opensubtitles",
        name: "OpenSubtitles",
        group: Group::Metadata,
        purpose: "Subtitles a file lacks",
        about: "Subtitles a file lacks, from OpenSubtitles.com: anyone signed in can search for a language and fetch one of what's found, once per file and language. What leaves the server: the video's OpenSubtitles hash (worked out from its size and its first and last 64 KB, which can't be turned back into the video), its TMDB or IMDb id with the season and episode, the language, and which subtitle to download. Nothing about who asked. The key and the login stay on the server. Fetched subtitles are kept in the data folder (subtitles/fetched/), never in the library. With languages set for new imports, the same is sent without anyone asking for each film or episode Melete imports that has no text subtitle in one of them, once per file and language, and a subtitle is fetched only when it was made for that very file; these count against the day's downloads like any other.",
        fields: &[
            field(
                "MELETE_OPENSUBTITLES_KEY",
                "API key",
                "The key of an app registered at opensubtitles.com (Consumers).",
                Input::Secret,
            )
            .needed_by(&[
                "MELETE_OPENSUBTITLES_USERNAME",
                "MELETE_OPENSUBTITLES_PASSWORD",
            ]),
            field(
                "MELETE_OPENSUBTITLES_USERNAME",
                "Username",
                "Optional: downloads then count against this account, which allows more of them a day.",
                Input::Text,
            ),
            field(
                "MELETE_OPENSUBTITLES_PASSWORD",
                "Password",
                "",
                Input::Secret,
            )
            .needed_by(&["MELETE_OPENSUBTITLES_USERNAME"]),
            field(
                "MELETE_OPENSUBTITLES_IMPORTS",
                "Fetch for new imports missing",
                "Optional: languages, such as en, fr, pt-br. A film or episode Melete imports without a text subtitle in one of them gets one made for that very file, if OpenSubtitles has it. Empty: only on request.",
                Input::Text,
            ),
        ],
    },
    Service {
        key: "styled_subtitles",
        name: "Styled subtitles feed",
        group: Group::Metadata,
        purpose: "Styled subtitles for anime episodes that have none",
        about: "Styled (ASS) subtitles and their fonts for anime episodes that have only plain subtitles or none, from a feed in the AnimeTosho style at an address you enter; Melete has none built in. Only when an admin asks, per episode or per series, from the series' Manage page. Whoever runs that address sees the series' title and episode number searched for, which release's files were asked about, and the server's address; nothing else about the household is sent. Subtitles are kept only when their timing fits the episode's video, in Melete's data folder, never in the library. Empty, nothing is ever asked, and subtitles already fetched are still shown.",
        fields: &[field(
            crate::styled_subtitles::feed::SETTING,
            "Feed address",
            "The feed's JSON address, https only, such as https://feed.example.org/json. Its operator sees each title and episode number searched.",
            Input::Text,
        )],
    },
    Service {
        key: "song_albums",
        name: "A song's album",
        group: Group::Downloading,
        purpose: "A requested song's album after it",
        about: "Once a requested song is in, want its album too, fetched after everything else: it's searched for on the indexers and Soulseek like any wanted album, which sends them its artist and title.",
        fields: &[field(
            "MELETE_SONG_ALBUMS",
            "Want a song's album after it",
            "",
            Input::Toggle { on: "on" },
        )],
    },
    certificates::CERTIFICATES,
    reach::HTTPS,
    reach::TUNNEL,
    alerts::WEBHOOK,
    alerts::EMAIL,
    party::PARTY,
];
