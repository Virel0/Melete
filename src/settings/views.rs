//! Every service as it's set up, and where each value comes from. A secret is only said to be set.

use super::*;

/// Where a setting's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    /// `.env`, which wins and can't be changed here.
    Environment,
    /// Stored through the web UI.
    Settings,
    /// Neither: the built-in default, or off.
    Default,
}

/// One setting as it's set up now, for the web UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldView {
    /// The environment variable it stands for.
    pub name: &'static str,
    /// What the web UI calls it.
    pub label: &'static str,
    /// A line on what to enter.
    pub hint: &'static str,
    /// How it's entered.
    pub input: Input,
    /// Its value, or its default when it's set nowhere and has one; never a secret's.
    pub value: Option<String>,
    /// Whether it has a value, from either place; the only word on a secret.
    pub set: bool,
    /// Where its value comes from.
    pub from: From,
    /// For a secret saved here, the settings of its service that removing it clears too, as
    /// things stand: those that can't be kept without it. Empty for any other setting.
    pub clears: Vec<&'static str>,
}

/// One outside service as it's set up now, for the web UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServiceView {
    /// The service's id in the API, e.g. "tmdb".
    pub key: &'static str,
    /// What the web UI calls it.
    pub name: &'static str,
    /// The group it's listed in.
    pub group: Group,
    /// The admin page it's set up on, which its group says.
    pub page: Page,
    /// A few words on what it's for, for its line in the list.
    pub purpose: &'static str,
    /// What it's for, and what leaves the server when it's on.
    pub about: &'static str,
    /// Whether it's in use as things stand.
    pub on: bool,
    /// Whether its Test tries to reach something; a setting of Melete's own has nothing to
    /// connect to.
    pub testable: bool,
    /// The component beside Melete it needs, if any, and whether it's set up.
    pub component: Option<Component>,
    /// The service it only works with, by key, when there's one: it's shown under that one, and
    /// stays off while that one is.
    pub needs: Option<&'static str>,
    /// What runs beside Melete for it, and how to start that, if anything does.
    pub turn_on: Option<TurnOn>,
    /// Its settings, in the order they're shown.
    pub fields: Vec<FieldView>,
}

/// A component beside Melete that a setting needs, such as Auto DJ the stem separator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Component {
    /// What it is, as a sentence names it: "stem separator".
    pub name: &'static str,
    /// Whether Melete is set up to reach it (its folders are set). Whether it's running
    /// shows only when it's given work.
    pub set_up: bool,
}

/// The component beside Melete that service `key` needs, as `config` sets it up.
fn component(config: &Config, key: &str) -> Option<Component> {
    match key {
        "trailers" => Some(Component {
            name: "trailer downloader",
            set_up: config.trailer_jobs.is_some(),
        }),
        "auto_dj" => Some(Component {
            name: "stem separator",
            set_up: config.stems.is_some(),
        }),
        _ => None,
    }
}

/// A container that runs beside Melete for a service, and how it's started: Melete has no
/// Docker socket, so compose starts it, from the files added to `COMPOSE_FILE` in `.env`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TurnOn {
    /// The compose files to add after `compose.yaml`, in the order they go in.
    pub compose_files: &'static [&'static str],
    /// What those files need set in `.env` first, by name; `.env.example` says what each is.
    pub env: &'static [&'static str],
}

const VPN_FILE: &str = "compose.vpn.yaml";
const VPN_ENV: [&str; 3] = [
    "MELETE_GLUETUN_ENV_FILE",
    "MELETE_GLUETUN_PROXY_PASSWORD",
    "MELETE_GLUETUN_ROLES_FILE",
];

/// What runs beside Melete for service `key`, if anything: Soulseek and trailers go through the
/// VPN, so its file comes first.
pub fn turn_on(key: &str) -> Option<TurnOn> {
    let (compose_files, env): (&[&str], &[&str]) = match key {
        "slskd" => (
            &[VPN_FILE, "compose.soulseek.yaml"],
            &[
                VPN_ENV[0],
                VPN_ENV[1],
                VPN_ENV[2],
                "MELETE_GLUETUN_CONTROL_KEY",
                "MELETE_SLSKD_API_KEY",
                "MELETE_SLSKD_APP_DIR",
                "MELETE_SLSKD_DOWNLOADS_DIR",
                "MELETE_SLSKD_WEB_PASSWORD",
                "MELETE_SLSKD_WEB_USERNAME",
                "MELETE_SOULSEEK_PASSWORD",
                "MELETE_SOULSEEK_USERNAME",
            ],
        ),
        "trailers" => (
            &[VPN_FILE, "compose.trailers.yaml"],
            &[
                VPN_ENV[0],
                VPN_ENV[1],
                VPN_ENV[2],
                "MELETE_TRAILER_JOBS_DIR",
            ],
        ),
        "vpn" => (&[VPN_FILE], &VPN_ENV),
        "flaresolverr" => (&["compose.flaresolverr.yaml"], &[]),
        "translation" => (&["compose.libretranslate.yaml"], &[]),
        "auto_dj" => (
            &["compose.stems.yaml"],
            &[
                "MELETE_MUSIC_DIR",
                "MELETE_STEMS_DATA_DIR",
                "MELETE_STEMS_JOBS_DIR",
                "MELETE_STEMS_MODELS_DIR",
            ],
        ),
        "certificates" => (&["compose.tls-acme.yaml"], &["MELETE_TLS_PORT"]),
        "https" => (
            &["compose.tls.yaml"],
            &["MELETE_TLS_CERT_DIR", "MELETE_TLS_PORT"],
        ),
        "tunnel" => (&["compose.tunnel.yaml"], &["MELETE_TUNNEL_PORT"]),
        _ => return None,
    };
    Some(TurnOn { compose_files, env })
}

/// The service a feature only works with, by key: trending and similar titles and trailers
/// online ask TMDB for what they show, and music titles' English is LibreTranslate's.
pub fn needs(key: &str) -> Option<&'static str> {
    match key {
        "discovery" => Some("tmdb"),
        "title_translation" => Some("translation"),
        _ => None,
    }
}

/// Whether a service is in use, leaving aside the one it needs.
pub(super) fn on(config: &Config, key: &str) -> bool {
    match key {
        "tmdb" => config.tmdb_token.is_some(),
        "musicbrainz" => config.musicbrainz,
        "album_covers" => config.covers_by_name,
        "deezer_search" => config.lookups.deezer,
        "open_library" => config.lookups.open_library,
        "mangaupdates" => config.lookups.mangaupdates,
        "styled_subtitles" => config.styled_subtitles_feed.is_some(),
        "lyrics" => config.lyrics,
        "translation" => config.translation.is_some(),
        "romanisation" => config.romanisation,
        "title_readings" => config.titles.readings,
        "title_translation" => config.titles.translation,
        "slskd" => config.slskd.is_some(),
        "downloads" => config.downloads.is_some(),
        "seedbox" => config
            .downloads
            .as_ref()
            .is_some_and(|d| d.seedbox.is_some()),
        "flaresolverr" => config.flaresolverr.is_some(),
        "song_albums" => config.song_albums,
        "auto_dj" => config.auto_dj,
        "trailers" => config.trailer_downloads,
        "intro_detection" => config.intro_detection,
        "trickplay" => config.trickplay,
        "offline_copies" => config.offline_copies,
        "local_ai" => config.local_ai,
        // Whole scans always run, on their schedule; Make room is always there to look at.
        "scans" | "make_room" | "transcoding" => true,
        "discovery" => config.discovery,
        "oidc" => config.oidc.is_some(),
        "certificates" => config.acme.is_some(),
        "https" => config.tls.is_some(),
        "tunnel" => config.tunnel.is_some(),
        "openrouter" => config.openrouter.is_some(),
        "opensubtitles" => config.opensubtitles.is_some(),
        "proxy" => config.proxy.at.is_some() && !config.proxy.through.is_empty(),
        "vpn" => config.vpn.is_some(),
        "webhook" => config.alerts.webhook.is_some(),
        "party" => config.party_url.is_some(),
        "email" => config.alerts.email.is_some(),
        _ => false,
    }
}

/// Every service as it's set up, `config` being what's running: group by group, in the order
/// the groups are listed, and within one in the catalogue's order.
pub fn views(
    config: &Config,
    stored: &HashMap<String, String>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Vec<ServiceView> {
    let mut services: Vec<&Service> = SERVICES.iter().collect();
    services.sort_by_key(|s| s.group);
    services
        .into_iter()
        .map(|service| ServiceView {
            key: service.key,
            name: service.name,
            group: service.group,
            page: service.group.page(),
            purpose: service.purpose,
            about: service.about,
            on: on(config, service.key) && needs(service.key).is_none_or(|n| on(config, n)),
            testable: crate::service_check::connects(service.key),
            component: component(config, service.key),
            needs: needs(service.key),
            turn_on: turn_on(service.key),
            fields: service
                .fields
                .iter()
                .map(|f| {
                    let (value, from) = match (
                        env(f.name).filter(|v| !v.trim().is_empty()),
                        stored.get(f.name),
                    ) {
                        (Some(v), _) => (Some(v), From::Environment),
                        (None, Some(v)) => (Some(v.clone()), From::Settings),
                        (None, None) => (None, From::Default),
                    };
                    let clears = if from == From::Settings && !f.needing_it.is_empty() {
                        let mut without = stored.clone();
                        without.remove(f.name);
                        super::saving::needing(service, &[f.name], &without, env)
                    } else {
                        Vec::new()
                    };
                    FieldView {
                        name: f.name,
                        label: f.label,
                        hint: f.hint,
                        input: f.input,
                        set: value.is_some(),
                        value: value.or_else(|| f.default.map(str::to_owned)).filter(|v| {
                            f.input != Input::Secret && address_error(f.name, v).is_none()
                        }),
                        from,
                        clears,
                    }
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The views with these settings in the environment and nothing stored.
    fn with(pairs: &'static [(&'static str, &'static str)]) -> Vec<ServiceView> {
        let env = move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        };
        let config = Config::from_env_and(env).unwrap();
        views(&config, &HashMap::new(), &env)
    }

    /// What a service needs, and whether it's on.
    fn of(views: &[ServiceView], key: &str) -> (Option<&'static str>, bool) {
        let view = views.iter().find(|s| s.key == key).unwrap();
        (view.needs, view.on)
    }

    #[test]
    fn what_needs_tmdb_says_so_and_is_off_without_its_token() {
        let without = with(&[("MELETE_DISCOVERY", "on")]);
        assert_eq!(of(&without, "discovery"), (Some("tmdb"), false));
        assert_eq!(of(&without, "tmdb"), (None, false));
        assert_eq!(of(&without, "musicbrainz").0, None);

        let token = with(&[("MELETE_DISCOVERY", "on"), ("MELETE_TMDB_TOKEN", "token")]);
        assert_eq!(of(&token, "discovery"), (Some("tmdb"), true));
        // Each service needed is one there is, and needs nothing itself.
        for view in &token {
            if let Some(needed) = view.needs {
                assert_eq!(of(&token, needed).0, None, "{}", view.key);
            }
        }
    }

    /// The names a compose file stops on when they aren't set (`${NAME:?...}`).
    fn required(file: &str) -> std::collections::BTreeSet<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        text.split("${")
            .skip(1)
            .filter_map(|rest| rest.split_once(":?").map(|(name, _)| name))
            .filter(|name| name.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn what_to_set_before_starting_is_what_the_compose_files_need() {
        let views = with(&[]);
        let mut seen = 0;
        for view in &views {
            let Some(turn_on) = view.turn_on else {
                continue;
            };
            seen += 1;
            let needed: std::collections::BTreeSet<String> = turn_on
                .compose_files
                .iter()
                .flat_map(|file| required(file))
                .collect();
            let listed: std::collections::BTreeSet<String> =
                turn_on.env.iter().map(|n| (*n).to_owned()).collect();
            assert_eq!(listed, needed, "{}", view.key);
            assert_eq!(
                listed.len(),
                turn_on.env.len(),
                "{} lists a name twice",
                view.key
            );
            // What shares the VPN's network comes after it.
            for (at, file) in turn_on.compose_files.iter().enumerate() {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
                let text = std::fs::read_to_string(&path).unwrap();
                if text.contains("service:gluetun") {
                    let before = turn_on.compose_files.get(..at).unwrap_or_default();
                    assert!(before.contains(&VPN_FILE), "{}", view.key);
                }
            }
        }
        assert_eq!(seen, 9);
    }
}
