//! What a Test leaves out: a service's stored secrets and usernames, when the values tried send
//! it somewhere other than where it's set up. Otherwise an admin's Test of a new address would
//! hand the stored password, key or login to whatever answers there.

use super::*;

pub(super) const IDENTITY: [&str; 4] = [
    "MELETE_SEEDBOX_HOST",
    "MELETE_SEEDBOX_PORT",
    "MELETE_SEEDBOX_USER",
    "MELETE_SEEDBOX_HOST_KEY",
];

/// A different SSH key or account changes who receives a password, even if the
/// address stays the same. Apply this to connection tests and saves. `saved` is what
/// applies now, `env` what's set in `.env`: that can't be given here, so a user or host key
/// from there stays as it is, and a password from there is never sent to another server.
pub(crate) fn check_seedbox_identity(
    changes: &HashMap<String, Option<String>>,
    saved: &dyn Fn(&str) -> Option<String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    const PASSWORD: &str = "MELETE_SEEDBOX_PASSWORD";
    let in_env = |name: &str| env(name).is_some_and(|v| !v.trim().is_empty());
    let changed = IDENTITY.iter().any(|&name| {
        let Some(value) = changes.get(name) else {
            return false;
        };
        let old = saved(name);
        let new = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
        if name == "MELETE_SEEDBOX_PORT" {
            return old.as_deref().unwrap_or("22") != new.unwrap_or("22");
        }
        old.as_deref() != new
    });
    // Removing a password must still allow clearing the rest of the login.
    let clearing = changes
        .get(PASSWORD)
        .is_some_and(|v| v.as_deref().is_none_or(|v| v.trim().is_empty()));
    if !changed || clearing {
        return Ok(());
    }
    if in_env(PASSWORD) {
        return Err(
            "The SFTP password is set in .env, so it isn't sent to a different server or account. Change the whole connection in .env, or remove the password there and restart Melete to set it here."
                .into(),
        );
    }
    if ["MELETE_SEEDBOX_USER", "MELETE_SEEDBOX_HOST_KEY", PASSWORD]
        .iter()
        .any(|&name| !changes.contains_key(name) && !in_env(name) && saved(name).is_some())
    {
        return Err(
            "For a new SFTP connection, supply the user, verified host key and password together."
                .into(),
        );
    }
    Ok(())
}

/// Whether `name` says where a service is reached: its address, host, port, kind of proxy or
/// issuer. Melete's own callback address (`…_REDIRECT_URL`) isn't one: nothing is sent there.
fn address(name: &str) -> bool {
    ["_HOST", "_PORT", "_TYPE", "_ISSUER"]
        .iter()
        .any(|end| name.ends_with(end))
        || (name.ends_with("_URL") && !name.ends_with("_REDIRECT_URL"))
}

/// Whether `field` is a login: a secret, or the user it goes with.
fn login(field: &Field) -> bool {
    field.input == Input::Secret
        || field.name.ends_with("_USERNAME")
        || field.name.ends_with("_USER")
}

/// Clears from `changes`, for a Test, each of service `key`'s logins the body didn't give, when
/// it changes where the service is reached (as `env`, else `stored`, has it); returns what was
/// left out, by label. Refused, saying why, when one left out is set in `.env`, which a Test can't
/// leave out.
pub fn withhold(
    key: &str,
    changes: &mut HashMap<String, Option<String>>,
    stored: &HashMap<String, String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<&'static str>, String> {
    let Some(service) = SERVICES.iter().find(|s| s.key == key) else {
        return Ok(Vec::new());
    };
    let now = |name: &str| {
        env(name)
            .filter(|v| !v.trim().is_empty())
            .or_else(|| stored.get(name).cloned())
    };
    if key == "seedbox" {
        check_seedbox_identity(changes, &now, env)?;
        return Ok(Vec::new());
    }
    let moved = changes.iter().any(|(name, value)| {
        let value = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
        address(name) && value != now(name).as_deref().map(str::trim)
    });
    if !moved {
        return Ok(Vec::new());
    }
    let mut withheld = Vec::new();
    for field in service.fields.iter().filter(|f| login(f)) {
        if changes.contains_key(field.name) || now(field.name).is_none() {
            continue;
        }
        if env(field.name).is_some_and(|v| !v.trim().is_empty()) {
            return Err(format!(
                "{} is set in .env, so it isn't tried at an address other than the one set up. Save the new address first, then test.",
                field.label
            ));
        }
        changes.insert(field.name.to_owned(), None);
        withheld.push(field.label);
    }
    Ok(withheld)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> HashMap<String, String> {
        [
            ("MELETE_PROXY_HOST", "192.168.1.10"),
            ("MELETE_PROXY_PORT", "1080"),
            ("MELETE_PROXY_USERNAME", "alice"),
            ("MELETE_PROXY_PASSWORD", "pw"),
            ("MELETE_DELUGE_URL", "https://seedbox.example/deluge"),
            ("MELETE_DELUGE_PASSWORD", "pw"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }

    fn changes(pairs: &[(&str, &str)]) -> HashMap<String, Option<String>> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), Some(v.to_string())))
            .collect()
    }

    const NO_ENV: &dyn Fn(&str) -> Option<String> = &|_| None;

    #[test]
    fn a_new_address_leaves_the_stored_login_out() {
        let mut moved = changes(&[("MELETE_PROXY_HOST", "203.0.113.9")]);
        let left = withhold("proxy", &mut moved, &stored(), NO_ENV).unwrap();
        assert_eq!(left, ["Username", "Password"]);
        assert_eq!(moved["MELETE_PROXY_PASSWORD"], None);
        assert_eq!(moved["MELETE_PROXY_USERNAME"], None);

        let mut deluge = changes(&[("MELETE_DELUGE_URL", "https://elsewhere.example/")]);
        let left = withhold("downloads", &mut deluge, &stored(), NO_ENV).unwrap();
        assert_eq!(left, ["Web UI password"]);
    }

    #[test]
    fn the_same_address_or_a_login_given_keeps_it() {
        let mut same = changes(&[
            ("MELETE_PROXY_HOST", "192.168.1.10"),
            ("MELETE_PROXY_TMDB", "on"),
        ]);
        assert!(
            withhold("proxy", &mut same, &stored(), NO_ENV)
                .unwrap()
                .is_empty()
        );
        assert!(!same.contains_key("MELETE_PROXY_PASSWORD"));

        let mut given = changes(&[
            ("MELETE_PROXY_PORT", "1081"),
            ("MELETE_PROXY_USERNAME", "bob"),
            ("MELETE_PROXY_PASSWORD", "other"),
        ]);
        assert!(
            withhold("proxy", &mut given, &stored(), NO_ENV)
                .unwrap()
                .is_empty()
        );
        assert_eq!(given["MELETE_PROXY_PASSWORD"].as_deref(), Some("other"));
    }

    #[test]
    fn one_set_in_env_refuses_the_test() {
        let env = |name: &str| (name == "MELETE_PROXY_PASSWORD").then(|| "from-env".to_owned());
        let mut moved = changes(&[("MELETE_PROXY_HOST", "203.0.113.9")]);
        let refused = withhold("proxy", &mut moved, &stored(), &env).unwrap_err();
        assert!(refused.starts_with("Password is set in .env"), "{refused}");
        assert!(!refused.contains("from-env"));
    }

    #[tokio::test]
    async fn seedbox_identity_changes_require_an_explicit_login_on_test_and_save() {
        let pool = crate::db::open_in_memory().await;
        let env = |name: &str| match name {
            "MELETE_DOWNLOADS" => Some("on".into()),
            "MELETE_DELUGE_URL" => Some("https://deluge.example".into()),
            "MELETE_DELUGE_PASSWORD" => Some("pw".into()),
            _ => None,
        };
        let original = changes(&[
            ("MELETE_SEEDBOX_HOST", "first.example"),
            ("MELETE_SEEDBOX_USER", "user"),
            ("MELETE_SEEDBOX_PASSWORD", "old-password"),
            (
                "MELETE_SEEDBOX_HOST_KEY",
                "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            ),
            ("MELETE_SEEDBOX_PATHS", "/downloads=/downloads"),
        ]);
        save(&pool, "seedbox", &original, &env)
            .await
            .unwrap()
            .unwrap();
        let before = crate::settings::stored(&pool).await.unwrap();
        for pair in [
            ("MELETE_SEEDBOX_HOST", "second.example"),
            ("MELETE_SEEDBOX_USER", "another"),
            ("MELETE_SEEDBOX_PORT", "2222"),
            (
                "MELETE_SEEDBOX_HOST_KEY",
                "SHA256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
            ),
        ] {
            let mut edit = changes(&[pair]);
            let refusal = withhold("seedbox", &mut edit, &before, &env).unwrap_err();
            assert!(!refusal.contains("old-password"));
            assert!(
                candidate(&pool, "seedbox", &edit, &env)
                    .await
                    .unwrap()
                    .is_err()
            );
            assert!(save(&pool, "seedbox", &edit, &env).await.unwrap().is_err());
        }
        assert_eq!(before, crate::settings::stored(&pool).await.unwrap());
        let mut unchanged = changes(&[
            ("MELETE_SEEDBOX_HOST", "first.example"),
            ("MELETE_SEEDBOX_PORT", "22"),
            ("MELETE_SEEDBOX_PATHS", "/downloads/new=/new"),
        ]);
        assert!(
            withhold("seedbox", &mut unchanged, &before, &env)
                .unwrap()
                .is_empty()
        );
        save(&pool, "seedbox", &unchanged, &env)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            crate::settings::stored(&pool).await.unwrap()["MELETE_SEEDBOX_PASSWORD"],
            "old-password"
        );
        let mut fresh = changes(&[
            ("MELETE_SEEDBOX_HOST", "second.example"),
            ("MELETE_SEEDBOX_USER", "new-user"),
            ("MELETE_SEEDBOX_PASSWORD", "new-password"),
            (
                "MELETE_SEEDBOX_HOST_KEY",
                "SHA256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
            ),
        ]);
        assert!(
            withhold("seedbox", &mut fresh, &before, &env)
                .unwrap()
                .is_empty()
        );
        save(&pool, "seedbox", &fresh, &env).await.unwrap().unwrap();
        assert_eq!(
            crate::settings::stored(&pool).await.unwrap()["MELETE_SEEDBOX_PASSWORD"],
            "new-password"
        );
        let remove = HashMap::from([("MELETE_SEEDBOX_PASSWORD".to_owned(), None)]);
        save(&pool, "seedbox", &remove, &env)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !crate::settings::stored(&pool)
                .await
                .unwrap()
                .contains_key("MELETE_SEEDBOX_HOST")
        );
    }

    #[tokio::test]
    async fn a_seedbox_login_partly_in_env_can_still_move_with_a_new_password() {
        const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let pool = crate::db::open_in_memory().await;
        let env = |name: &str| match name {
            "MELETE_DOWNLOADS" => Some("on".into()),
            "MELETE_DELUGE_URL" => Some("https://deluge.example".into()),
            "MELETE_DELUGE_PASSWORD" => Some("pw".into()),
            "MELETE_SEEDBOX_USER" => Some("user".into()),
            "MELETE_SEEDBOX_HOST_KEY" => Some(KEY.into()),
            _ => None,
        };
        let original = changes(&[
            ("MELETE_SEEDBOX_HOST", "first.example"),
            ("MELETE_SEEDBOX_PASSWORD", "old-password"),
            ("MELETE_SEEDBOX_PATHS", "/downloads=/downloads"),
        ]);
        save(&pool, "seedbox", &original, &env)
            .await
            .unwrap()
            .unwrap();
        // The stored password still never follows the host on its own.
        let host_only = changes(&[("MELETE_SEEDBOX_HOST", "second.example")]);
        assert!(
            save(&pool, "seedbox", &host_only, &env)
                .await
                .unwrap()
                .is_err()
        );
        let moved = changes(&[
            ("MELETE_SEEDBOX_HOST", "second.example"),
            ("MELETE_SEEDBOX_PASSWORD", "new-password"),
        ]);
        let before = crate::settings::stored(&pool).await.unwrap();
        assert!(
            withhold("seedbox", &mut moved.clone(), &before, &env)
                .unwrap()
                .is_empty()
        );
        save(&pool, "seedbox", &moved, &env).await.unwrap().unwrap();
        let after = crate::settings::stored(&pool).await.unwrap();
        assert_eq!(after["MELETE_SEEDBOX_HOST"], "second.example");
        assert_eq!(after["MELETE_SEEDBOX_PASSWORD"], "new-password");
    }

    #[test]
    fn a_seedbox_password_in_env_is_not_sent_to_another_server() {
        let env = |name: &str| (name == "MELETE_SEEDBOX_PASSWORD").then(|| "from-env".to_owned());
        let stored =
            HashMap::from([("MELETE_SEEDBOX_HOST".to_owned(), "first.example".to_owned())]);
        let mut moved = changes(&[("MELETE_SEEDBOX_HOST", "second.example")]);
        let refused = withhold("seedbox", &mut moved, &stored, &env).unwrap_err();
        assert!(refused.contains("set in .env"), "{refused}");
        assert!(!refused.contains("from-env"));
        let mut same = changes(&[("MELETE_SEEDBOX_HOST", "first.example")]);
        assert!(withhold("seedbox", &mut same, &stored, &env).is_ok());
    }
}
