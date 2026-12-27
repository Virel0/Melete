//! These fields are visible in settings. A provider's sign-in link must
//! never be treated as an ordinary server name, even with downloads off.
use std::net::Ipv6Addr;

fn host(value: &str) -> bool {
    if value.contains(':') {
        return value.parse::<Ipv6Addr>().is_ok();
    }
    let name = value.strip_suffix('.').unwrap_or(value);
    name.len() <= 253
        && name.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        })
}

/// A fixed error for unsafe values in the visible download address fields.
/// Never repeat a rejected link in an error or the settings view.
pub(crate) fn address_error(name: &str, value: &str) -> Option<&'static str> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    match name {
        "MELETE_SEEDBOX_HOST" if !host(value) => {
            Some("Use the SFTP host alone. Enter the port and login separately.")
        }
        "MELETE_SEEDBOX_PORT"
            if !value.bytes().all(|c| c.is_ascii_digit())
                || value.parse::<u16>().unwrap_or(0) == 0 =>
        {
            Some("Use an SFTP port from 1 to 65535.")
        }
        "MELETE_DELUGE_URL"
            if value.contains(['@', '?', '#', '\\'])
                || value.chars().any(char::is_whitespace)
                || !reqwest::Url::parse(value).is_ok_and(|u| {
                    matches!(u.scheme(), "http" | "https")
                        && u.host().is_some()
                        && u.username().is_empty()
                        && u.password().is_none()
                }) =>
        {
            Some(
                "Use the Deluge Web address without a login, query or fragment. Enter its password separately.",
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Refused, candidate, save, stored, views};
    use std::collections::HashMap;
    const HOST: &str = "MELETE_SEEDBOX_HOST";
    const PORT: &str = "MELETE_SEEDBOX_PORT";
    const WEB: &str = "MELETE_DELUGE_URL";

    #[test]
    fn separate_addresses_keep_local_services_and_ipv6() {
        for name in [
            "box.example.",
            "download_server",
            "127.0.0.1",
            "fd7a:115c:a1e0::1",
        ] {
            assert_eq!(address_error(HOST, name), None);
        }
        for port in ["1", "22", "65535"] {
            assert_eq!(address_error(PORT, port), None);
        }
        for url in [
            "http://deluge:8112",
            "https://example.org/proxy/deluge/",
            "http://[::1]:8112",
        ] {
            assert_eq!(address_error(WEB, url), None);
        }
        assert_eq!(address_error("MELETE_SEEDBOX_PASSWORD", "@/?#"), None);
    }

    #[tokio::test]
    async fn provider_links_never_reach_tests_storage_or_settings_views() {
        let pool = crate::db::open_in_memory().await;
        let config = crate::config::Config::from_env_and(|_| None).unwrap();
        for (name, value) in [
            (HOST, "sftp://user:private@box.example:2210"),
            (HOST, "host:22"),
            (HOST, "[::1]:22"),
            (HOST, "host/path"),
            (HOST, "box%40example"),
            (PORT, "65536"),
            (PORT, "0"),
            (WEB, "https://name:private@box.example"),
            (WEB, "https://box.example/?token=private"),
            (WEB, "https://box.example/#private"),
            (WEB, "https://box.example\\@private"),
        ] {
            let service = if name == WEB { "downloads" } else { "seedbox" };
            let input = HashMap::from([(name.into(), Some(value.into()))]);
            let Err(Refused::Invalid(message)) =
                candidate(&pool, service, &input, &|_| None).await.unwrap()
            else {
                panic!("should refuse before testing")
            };
            assert!(!message.contains("private"));
            assert!(matches!(
                save(&pool, service, &input, &|_| None).await.unwrap(),
                Err(Refused::Invalid(_))
            ));
            assert!(stored(&pool).await.unwrap().is_empty());
            let old = HashMap::from([(name.into(), value.into())]);
            let fields = views(&config, &old, &|_| None);
            let field = fields
                .iter()
                .flat_map(|s| &s.fields)
                .find(|f| f.name == name)
                .unwrap();
            assert!(field.set && field.value.is_none());
        }
    }
}
