//! Saving a service's settings, refused unless they hold together, and putting them back after a
//! change that couldn't be set up.

use super::*;

/// Puts `names` back as they were in `before`, after a change that couldn't be set up.
pub async fn restore<'a>(
    pool: &SqlitePool,
    names: impl Iterator<Item = &'a String>,
    before: &HashMap<String, String>,
) -> sqlx::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    let sealing = crate::secrets::sealing(&mut *tx).await?;
    for name in names {
        match before.get(name) {
            Some(value) => {
                sqlx::query(
                    "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, ?)
                     ON CONFLICT (name) DO UPDATE SET value = excluded.value",
                )
                .bind(name)
                .bind(to_store(sealing, name, value)?)
                .bind(unix_now())
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM settings WHERE name = ?")
                    .bind(name)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    tx.commit().await
}

/// A change refused, and why.
#[derive(Debug, PartialEq)]
pub enum Refused {
    NoService,
    Invalid(String),
}

/// Why a value can't be what a setting entered this way takes; None when it can.
fn refused_value(name: &str, input: Input, value: &str) -> Option<String> {
    if let Some(reason) = address_error(name, value) {
        return Some(reason.to_owned());
    }
    match input {
        Input::Toggle { on } if value != on && value != "off" => {
            return Some(format!("{name} is {on} or off"));
        }
        Input::Choice { options } if !options.iter().any(|o| o.value == value) => {
            let all: Vec<&str> = options.iter().map(|o| o.value).collect();
            return Some(format!("{name} is one of {}", all.join(", ")));
        }
        _ => {}
    }
    (value.chars().count() > 2000 || value.contains(['\n', '\r', '\0']))
        .then(|| format!("{name} must be one line of at most 2000 characters"))
}

/// The configuration a service's settings would make with `changes` (each named one set to its
/// value, or cleared when it's None or empty; ones left out as they are), and the settings
/// stored then. Refused unless every name is the service's, none is set in the environment, and
/// the configuration holds together. A secret removed takes with it the settings that can't be
/// kept without it ([`Field::needing_it`]), whatever `changes` says of them.
pub async fn candidate(
    pool: &SqlitePool,
    service: &str,
    changes: &HashMap<String, Option<String>>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> anyhow::Result<Result<(Config, HashMap<String, String>), Refused>> {
    Ok(made(pool, service, changes, env)
        .await?
        .map(|(config, next, _)| (config, next)))
}

/// [`candidate`], with the settings cleared because a secret they need was removed.
async fn made(
    pool: &SqlitePool,
    service: &str,
    changes: &HashMap<String, Option<String>>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> anyhow::Result<Result<(Config, HashMap<String, String>, Vec<&'static str>), Refused>> {
    let Some(service) = SERVICES.iter().find(|s| s.key == service) else {
        return Ok(Err(Refused::NoService));
    };
    let mut next = stored(pool).await?;
    if service.key == "seedbox"
        && let Err(why) = check_seedbox_identity(changes, &lookup(&next, env), env)
    {
        return Ok(Err(Refused::Invalid(why)));
    }
    let mut removed = Vec::new();
    for (name, value) in changes {
        let Some(field) = service.fields.iter().find(|f| f.name == name.as_str()) else {
            return Ok(Err(Refused::Invalid(format!(
                "{name} isn't one of {}'s settings",
                service.name
            ))));
        };
        if env(name).is_some_and(|v| !v.trim().is_empty()) {
            return Ok(Err(Refused::Invalid(format!(
                "{name} is set in .env, which wins; to change it here, remove that line from .env and restart Melete"
            ))));
        }
        let value = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
        if let Some(why) = value.and_then(|v| refused_value(name, field.input, v)) {
            return Ok(Err(Refused::Invalid(why)));
        }
        match value {
            Some(v) => next.insert(name.clone(), v.to_owned()),
            None => {
                if field.input == Input::Secret {
                    removed.push(field.name);
                }
                next.remove(name)
            }
        };
    }
    let cleared = needing(service, &removed, &next, env);
    for name in &cleared {
        next.remove(*name);
    }
    // The whole configuration has to hold together before anything is kept or tried.
    match Config::from_env_and(lookup(&next, env)) {
        Ok(config) => Ok(Ok((config, next, cleared))),
        Err(err) => Ok(Err(Refused::Invalid(format!("{err:#}")))),
    }
}

/// What else of `service` has to go for `next` to hold together once the secrets `removed` are
/// gone: the settings that can't be kept without them, those stored and not given in the
/// environment. None when `next` holds together already, or clearing them wouldn't make it.
pub(super) fn needing(
    service: &Service,
    removed: &[&str],
    next: &HashMap<String, String>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Vec<&'static str> {
    if removed.is_empty() || Config::from_env_and(lookup(next, env)).is_ok() {
        return Vec::new();
    }
    let mut names: Vec<&'static str> = Vec::new();
    for field in service.fields.iter().filter(|f| removed.contains(&f.name)) {
        for name in field.needing_it {
            let in_env = env(name).is_some_and(|v| !v.trim().is_empty());
            if next.contains_key(*name) && !in_env && !names.contains(name) {
                names.push(name);
            }
        }
    }
    let mut fewer = next.clone();
    for name in &names {
        fewer.remove(*name);
    }
    match Config::from_env_and(lookup(&fewer, env)) {
        Ok(_) => names,
        Err(_) => Vec::new(),
    }
}

/// Saves a service's settings, as [`candidate`] takes them, clearing what a removed secret
/// takes with it. Returns the configuration to run with.
pub async fn save(
    pool: &SqlitePool,
    service: &str,
    changes: &HashMap<String, Option<String>>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> anyhow::Result<Result<Config, Refused>> {
    let (config, next, cleared) = match made(pool, service, changes, env).await? {
        Ok(made) => made,
        Err(refused) => return Ok(Err(refused)),
    };
    let mut tx = crate::db::write(pool).await?;
    if service == "seedbox" {
        // Recheck under the write lock. A concurrent save may have changed
        // the account since validation. Only password presence is needed.
        let current = sqlx::query_as::<_, (String, String)>(
            "SELECT name, CASE WHEN name = 'MELETE_SEEDBOX_PASSWORD' THEN 'set' ELSE value END
             FROM settings WHERE name GLOB 'MELETE_SEEDBOX_*'",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        if let Err(why) = check_seedbox_identity(changes, &lookup(&current, env), env) {
            return Ok(Err(Refused::Invalid(why)));
        }
        if withholding::IDENTITY.iter().any(|&name| {
            !changes.contains_key(name)
                && !cleared.contains(&name)
                && current.get(name) != next.get(name)
        }) {
            return Ok(Err(Refused::Invalid(
                "The SFTP account changed. Reload its settings and try again.".into(),
            )));
        }
    }
    let sealing = crate::secrets::sealing(&mut *tx).await?;
    let mut names: Vec<&str> = changes.keys().map(String::as_str).collect();
    names.extend(cleared.iter().filter(|n| !changes.contains_key(**n)));
    for name in names {
        match next.get(name) {
            Some(value) => {
                sqlx::query(
                    "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, ?)
                     ON CONFLICT (name) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                )
                .bind(name)
                .bind(to_store(sealing, name, value)?)
                .bind(unix_now())
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM settings WHERE name = ?")
                    .bind(name)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(Ok(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// An environment of these variables only.
    fn env_of(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> + Sync {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    fn change(pairs: &[(&str, Option<&str>)]) -> HashMap<String, Option<String>> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.map(str::to_owned)))
            .collect()
    }

    /// Each service with a secret, set up so it works: the settings saved before (another
    /// service's, which this one needs), then its own.
    type Setup = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static [(&'static str, &'static str)],
    );
    const WORKING: &[Setup] = &[
        ("tmdb", &[], &[("MELETE_TMDB_TOKEN", "t")]),
        (
            "translation",
            &[],
            &[
                ("MELETE_LIBRETRANSLATE_URL", "http://libretranslate:5000"),
                ("MELETE_LIBRETRANSLATE_API_KEY", "k"),
            ],
        ),
        (
            "slskd",
            &[],
            &[
                ("MELETE_SLSKD_URL", "http://slskd:5030"),
                ("MELETE_SLSKD_API_KEY", "k"),
                ("MELETE_SLSKD_DOWNLOADS", "/downloads"),
            ],
        ),
        (
            "downloads",
            &[],
            &[
                ("MELETE_DOWNLOADS", "on"),
                ("MELETE_DELUGE_URL", "https://downloads.example/deluge"),
                ("MELETE_DELUGE_PASSWORD", "p"),
            ],
        ),
        (
            "seedbox",
            &[
                ("MELETE_DOWNLOADS", "on"),
                ("MELETE_DELUGE_URL", "https://downloads.example/deluge"),
                ("MELETE_DELUGE_PASSWORD", "p"),
            ],
            &[
                ("MELETE_SEEDBOX_HOST", "sftp.example"),
                ("MELETE_SEEDBOX_PORT", "22"),
                ("MELETE_SEEDBOX_USER", "alice"),
                ("MELETE_SEEDBOX_PASSWORD", "p"),
                (
                    "MELETE_SEEDBOX_HOST_KEY",
                    "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                ),
                ("MELETE_SEEDBOX_PATHS", "/home/user/Completed=/Completed"),
            ],
        ),
        (
            "oidc",
            &[],
            &[
                (
                    "MELETE_OIDC_ISSUER",
                    "https://auth.example/application/o/melete/",
                ),
                ("MELETE_OIDC_CLIENT_ID", "melete"),
                ("MELETE_OIDC_CLIENT_SECRET", "s"),
                (
                    "MELETE_OIDC_REDIRECT_URL",
                    "https://melete.example/api/v1/auth/oidc/callback",
                ),
                ("MELETE_OIDC_NAME", "Sign-in"),
            ],
        ),
        (
            "openrouter",
            &[],
            &[
                ("MELETE_OPENROUTER_KEY", "k"),
                ("MELETE_OPENROUTER_MODEL", "openrouter/auto"),
                ("MELETE_AI_PICKS", "on"),
            ],
        ),
        (
            "opensubtitles",
            &[],
            &[
                ("MELETE_OPENSUBTITLES_KEY", "k"),
                ("MELETE_OPENSUBTITLES_USERNAME", "alice"),
                ("MELETE_OPENSUBTITLES_PASSWORD", "p"),
                ("MELETE_OPENSUBTITLES_IMPORTS", "en"),
            ],
        ),
        (
            "certificates",
            &[],
            &[
                ("MELETE_ACME_DOMAIN", "example.org"),
                ("MELETE_ACME_DESEC_TOKEN", "t"),
            ],
        ),
        (
            "webhook",
            &[],
            &[("MELETE_ALERT_WEBHOOK_URL", "https://alerts.example/melete")],
        ),
        (
            "email",
            &[],
            &[
                ("MELETE_SMTP_HOST", "smtp.example"),
                ("MELETE_SMTP_USERNAME", "alice"),
                ("MELETE_SMTP_PASSWORD", "p"),
                ("MELETE_ALERT_EMAIL_FROM", "melete@example.com"),
                ("MELETE_ALERT_EMAIL_TO", "alice@example.com"),
            ],
        ),
        (
            "proxy",
            &[],
            &[
                ("MELETE_PROXY_HOST", "192.168.1.10"),
                ("MELETE_PROXY_PORT", "1080"),
                ("MELETE_PROXY_USERNAME", "alice"),
                ("MELETE_PROXY_PASSWORD", "p"),
            ],
        ),
        (
            "vpn",
            &[],
            &[
                ("MELETE_VPN_URL", "http://gluetun:8000"),
                ("MELETE_VPN_KEY", "k"),
            ],
        ),
    ];

    /// A service of the catalogue, by its key.
    fn service(key: &str) -> &'static Service {
        SERVICES.iter().find(|s| s.key == key).unwrap()
    }

    /// The whole of `settings` as a change.
    fn all(settings: &[(&str, &str)]) -> HashMap<String, Option<String>> {
        settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Some((*v).to_owned())))
            .collect()
    }

    /// A fresh database with `setup` saved, and nothing in the environment.
    async fn working(setup: &Setup) -> SqlitePool {
        let (key, before, own) = setup;
        let pool = db::open_in_memory().await;
        let none = |_: &str| None;
        if !before.is_empty() {
            save(&pool, "downloads", &all(before), &none)
                .await
                .unwrap()
                .unwrap();
        }
        let saved = save(&pool, key, &all(own), &none).await.unwrap();
        assert!(saved.is_ok(), "{key}: {saved:?}");
        pool
    }

    /// Each secret of the catalogue, in a working setup, can be removed with a single save of
    /// the form as the web UI sends it (every other setting given as it is), and what can't be
    /// kept without it goes too.
    #[tokio::test]
    async fn every_secret_can_be_removed_alone_from_a_working_setup() {
        let mut seen = Vec::new();
        for setup in WORKING {
            let (key, _, own) = setup;
            for secret in service(key)
                .fields
                .iter()
                .filter(|f| f.input == Input::Secret)
            {
                seen.push(secret.name);
                let pool = working(setup).await;
                let mut form: HashMap<String, Option<String>> = all(own);
                form.remove(secret.name);
                form.insert(secret.name.to_owned(), None);
                let none = |_: &str| None;
                let saved = save(&pool, key, &form, &none).await.unwrap();
                assert!(saved.is_ok(), "{key} {}: {saved:?}", secret.name);
                let kept = stored(&pool).await.unwrap();
                assert!(!kept.contains_key(secret.name), "{}", secret.name);
            }
        }
        let mut secrets: Vec<&str> = SERVICES
            .iter()
            .flat_map(|s| s.fields)
            .filter(|f| f.input == Input::Secret)
            .map(|f| f.name)
            .collect();
        seen.sort_unstable();
        secrets.sort_unstable();
        assert_eq!(seen, secrets, "every secret has a working setup here");
    }

    /// Each name a secret takes with it is a setting of the same service, and not a secret's
    /// own name.
    #[test]
    fn what_a_secret_takes_with_it_is_its_own_services() {
        for s in SERVICES {
            for f in s.fields {
                assert!(
                    f.needing_it.is_empty() || f.input == Input::Secret,
                    "{}",
                    f.name
                );
                for name in f.needing_it {
                    assert!(
                        name != &f.name && s.fields.iter().any(|o| o.name == *name),
                        "{}: {name}",
                        f.name
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn removing_openrouters_key_turns_it_off_and_clears_its_model() {
        let setup = WORKING.iter().find(|s| s.0 == "openrouter").unwrap();
        let pool = working(setup).await;
        let none = |_: &str| None;
        let config = crate::settings::load(&pool).await.unwrap();
        let view = |config: &Config, stored: &HashMap<String, String>| {
            views(config, stored, &none)
                .into_iter()
                .find(|s| s.key == "openrouter")
                .unwrap()
        };
        let before = view(&config, &stored(&pool).await.unwrap());
        assert!(before.on);
        assert_eq!(before.fields[0].clears, ["MELETE_OPENROUTER_MODEL"]);
        assert!(before.fields[1].clears.is_empty());

        // As the form sends it: the key removed, the model and AI picks as they are.
        let form = change(&[
            ("MELETE_OPENROUTER_KEY", None),
            ("MELETE_OPENROUTER_MODEL", Some("openrouter/auto")),
            ("MELETE_AI_PICKS", Some("on")),
        ]);
        let config = save(&pool, "openrouter", &form, &none)
            .await
            .unwrap()
            .unwrap();
        assert!(config.openrouter.is_none(), "nothing is sent to OpenRouter");
        let kept = stored(&pool).await.unwrap();
        assert!(!kept.contains_key("MELETE_OPENROUTER_KEY"));
        assert!(!kept.contains_key("MELETE_OPENROUTER_MODEL"));
        assert_eq!(kept["MELETE_AI_PICKS"], "on", "a switch is kept for later");
        let after = view(&config, &kept);
        assert!(!after.on);
        assert!(after.fields.iter().all(|f| f.clears.is_empty()));
    }

    /// A setting given in .env can't be cleared from here, so removing the secret it needs is
    /// still refused, and nothing changes.
    #[tokio::test]
    async fn what_needs_a_secret_in_the_environment_keeps_it() {
        let pool = db::open_in_memory().await;
        let env = env_of(&[("MELETE_OPENROUTER_MODEL", "vendor/model")]);
        save(
            &pool,
            "openrouter",
            &change(&[("MELETE_OPENROUTER_KEY", Some("k"))]),
            &env,
        )
        .await
        .unwrap()
        .unwrap();
        let config =
            crate::config::Config::from_env_and(lookup(&stored(&pool).await.unwrap(), &env))
                .unwrap();
        let view = views(&config, &stored(&pool).await.unwrap(), &env);
        let openrouter = view.iter().find(|s| s.key == "openrouter").unwrap();
        assert!(openrouter.fields[0].clears.is_empty());
        let refused = save(
            &pool,
            "openrouter",
            &change(&[("MELETE_OPENROUTER_KEY", None)]),
            &env,
        )
        .await
        .unwrap();
        match refused {
            Err(Refused::Invalid(why)) => assert!(
                why.contains(
                    "MELETE_OPENROUTER_MODEL is set, so MELETE_OPENROUTER_KEY is needed too"
                ),
                "{why}"
            ),
            other => panic!("{other:?}"),
        }
        assert_eq!(stored(&pool).await.unwrap()["MELETE_OPENROUTER_KEY"], "k");
    }

    /// The deSEC token is needed by the DNS challenge alone: removing it under TLS-ALPN leaves
    /// the domain, and Certificates on.
    #[tokio::test]
    async fn the_domain_goes_with_the_token_only_when_the_challenge_needs_it() {
        let pool = db::open_in_memory().await;
        let env = env_of(&[("MELETE_TLS_BIND", "0.0.0.0:8443")]);
        let setup = change(&[
            ("MELETE_ACME_DOMAIN", Some("melete.example.org")),
            ("MELETE_ACME_CHALLENGE", Some("tls-alpn")),
            ("MELETE_ACME_DESEC_TOKEN", Some("t")),
        ]);
        save(&pool, "certificates", &setup, &env)
            .await
            .unwrap()
            .unwrap();
        let removed = change(&[
            ("MELETE_ACME_DESEC_TOKEN", None),
            ("MELETE_ACME_DOMAIN", Some("melete.example.org")),
        ]);
        let config = save(&pool, "certificates", &removed, &env)
            .await
            .unwrap()
            .unwrap();
        assert!(config.acme.is_some());
        let kept = stored(&pool).await.unwrap();
        assert_eq!(kept["MELETE_ACME_DOMAIN"], "melete.example.org");
        assert!(!kept.contains_key("MELETE_ACME_DESEC_TOKEN"));

        let dns = WORKING.iter().find(|s| s.0 == "certificates").unwrap();
        let pool = working(dns).await;
        let none = |_: &str| None;
        let config = save(&pool, "certificates", &removed, &none)
            .await
            .unwrap()
            .unwrap();
        assert!(config.acme.is_none());
        assert!(
            !stored(&pool)
                .await
                .unwrap()
                .contains_key("MELETE_ACME_DOMAIN")
        );
    }

    /// OpenRouter's switch shows on while it's set nowhere, and turned off, its key is still
    /// said to be set.
    #[tokio::test]
    async fn openrouters_switch_is_on_by_default_and_off_keeps_the_key() {
        let pool = db::open_in_memory().await;
        let none = |_: &str| None;
        let view = |config: &Config, stored: &HashMap<String, String>| {
            views(config, stored, &none)
                .into_iter()
                .find(|s| s.key == "openrouter")
                .unwrap()
        };
        let switch = |v: &ServiceView| {
            let f = v
                .fields
                .iter()
                .find(|f| f.name == "MELETE_OPENROUTER")
                .unwrap();
            (f.value.clone(), f.set)
        };
        let config = save(
            &pool,
            "openrouter",
            &change(&[("MELETE_OPENROUTER_KEY", Some("k"))]),
            &none,
        )
        .await
        .unwrap()
        .unwrap();
        let on = view(&config, &stored(&pool).await.unwrap());
        assert!(on.on);
        assert_eq!(switch(&on), (Some("on".to_owned()), false), "on by default");

        let config = save(
            &pool,
            "openrouter",
            &change(&[("MELETE_OPENROUTER", Some("off"))]),
            &none,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(config.openrouter.is_none());
        let off = view(&config, &stored(&pool).await.unwrap());
        assert!(!off.on);
        assert_eq!(switch(&off), (Some("off".to_owned()), true));
        assert!(off.fields[0].set, "the key is kept");
    }
}
