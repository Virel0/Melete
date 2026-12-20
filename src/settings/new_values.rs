//! New values for what runs beside Melete, to copy by hand: the keys and logins slskd and Gluetun
//! share with Melete, made from the OS's randomness. Melete writes neither container's files:
//! slskd's settings file outranks its environment and can set what it shares and scripts it
//! runs, and Gluetun's settings choose where the VPN goes, which no key of Melete's may change.
//! So the values are made here, shown once, and kept nowhere; the admin puts them in `.env`, the
//! roles file and Settings.

use serde::Serialize;

/// One value: the variable or setting it's for, and what to do with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Value {
    /// The environment variable (or setting) it's for.
    pub name: &'static str,
    /// The value; empty when it's the admin's own to fill in (a Soulseek account).
    pub value: String,
    /// Where it goes, or what to put in when it's empty.
    pub note: &'static str,
}

/// A file to make by hand, with its whole text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct File {
    /// What it's called, as `.env` points to it.
    pub name: &'static str,
    /// What it holds.
    pub text: String,
}

/// What a feature needs made, all new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewValues {
    /// Lines for `.env`, in order.
    pub env: Vec<Value>,
    /// Values for Melete's own Settings.
    pub settings: Vec<Value>,
    /// Files to make beside `.env`.
    pub files: Vec<File>,
}

impl NewValues {
    /// The `.env` lines as they're pasted.
    pub fn env_text(&self) -> String {
        self.env
            .iter()
            .map(|v| format!("{}={}\n", v.name, v.value))
            .collect()
    }
}

/// Gluetun's roles file, as the repository's example has it, with its keys empty.
const ROLES_EXAMPLE: &str = include_str!("../../gluetun-roles.example.toml");

/// New values for feature `key`: Soulseek (`slskd`) or the VPN (`vpn`). None for any other.
///
/// # Errors
/// When the OS has no randomness to give.
pub fn new_values(key: &str) -> Option<anyhow::Result<NewValues>> {
    match key {
        "slskd" => Some(slskd()),
        "vpn" => Some(vpn()),
        _ => None,
    }
}

fn slskd() -> anyhow::Result<NewValues> {
    Ok(NewValues {
        env: vec![
            Value {
                name: "MELETE_SLSKD_API_KEY",
                value: hex(32)?,
                note: "Melete's key for slskd's API; compose.soulseek.yaml gives it to slskd with the ReadWrite role, and Melete reads it from .env.",
            },
            Value {
                name: "MELETE_SLSKD_WEB_USERNAME",
                value: "melete".into(),
                note: "The login for slskd's own web page.",
            },
            Value {
                name: "MELETE_SLSKD_WEB_PASSWORD",
                value: hex(24)?,
                note: "Its password.",
            },
            Value {
                name: "MELETE_SOULSEEK_USERNAME",
                value: String::new(),
                note: "Your Soulseek account's name: put it in yourself.",
            },
            Value {
                name: "MELETE_SOULSEEK_PASSWORD",
                value: String::new(),
                note: "Its password: put it in yourself.",
            },
        ],
        settings: Vec::new(),
        files: Vec::new(),
    })
}

fn vpn() -> anyhow::Result<NewValues> {
    let (slskd_key, melete_key, proxy) = (gluetun_key()?, gluetun_key()?, hex(24)?);
    Ok(NewValues {
        env: vec![
            Value {
                name: "MELETE_GLUETUN_PROXY_PASSWORD",
                value: proxy.clone(),
                note: "The password of Gluetun's HTTP proxy, user melete.",
            },
            Value {
                name: "MELETE_GLUETUN_CONTROL_KEY",
                value: slskd_key.clone(),
                note: "slskd's key for Gluetun's control server, the slskd role's in the roles file.",
            },
        ],
        settings: vec![
            Value {
                name: "MELETE_VPN_KEY",
                value: melete_key.clone(),
                note: "Melete's key for Gluetun's control server, the melete role's in the roles file: Melete's key, under VPN (Gluetun) here.",
            },
            Value {
                name: "MELETE_PROXY_PASSWORD",
                value: proxy,
                note: "The proxy's password again: Password, under Proxy, with host gluetun, port 8888 and user melete.",
            },
        ],
        files: vec![File {
            name: "gluetun-roles.toml",
            text: roles(&slskd_key, &melete_key),
        }],
    })
}

/// The roles file with slskd's role's key and then Melete's filled in.
fn roles(slskd_key: &str, melete_key: &str) -> String {
    let empty = "apikey = \"\"";
    let mut keys = [slskd_key, melete_key].into_iter();
    let mut text = String::with_capacity(ROLES_EXAMPLE.len() + 64);
    let mut rest = ROLES_EXAMPLE;
    while let Some(at) = rest.find(empty) {
        text.push_str(&rest[..at]);
        text.push_str(&format!("apikey = \"{}\"", keys.next().unwrap_or_default()));
        rest = &rest[at + empty.len()..];
    }
    text.push_str(rest);
    text
}

/// `bytes` random bytes as hex.
fn hex(bytes: usize) -> anyhow::Result<String> {
    let mut made = vec![0u8; bytes];
    getrandom::fill(&mut made).map_err(|e| anyhow::anyhow!("no randomness available: {e}"))?;
    Ok(made.iter().map(|b| format!("{b:02x}")).collect())
}

/// A key as `gluetun genkey` makes one: 22 characters of base 58.
fn gluetun_key() -> anyhow::Result<String> {
    const ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let mut key = String::with_capacity(22);
    while key.len() < 22 {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no randomness available: {e}"))?;
        // Only bytes below 232 (4 × 58), so each character is as likely as any other.
        for b in bytes.into_iter().filter(|b| *b < 232) {
            if key.len() == 22 {
                break;
            }
            key.push(char::from(ALPHABET[usize::from(b % 58)]));
        }
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_feature_gets_fresh_values_and_the_rest_none() {
        let a = new_values("slskd").unwrap().unwrap();
        let b = new_values("slskd").unwrap().unwrap();
        assert_eq!(a.env[0].name, "MELETE_SLSKD_API_KEY");
        assert_eq!(a.env[0].value.len(), 64);
        assert_ne!(a.env[0].value, b.env[0].value, "made new each time");
        assert!(a.env_text().contains("\nMELETE_SOULSEEK_USERNAME=\n"));
        assert!(new_values("tmdb").is_none());
    }

    #[test]
    fn the_vpns_keys_match_across_env_settings_and_the_roles_file() {
        let made = new_values("vpn").unwrap().unwrap();
        let value = |list: &[Value], name: &str| {
            list.iter()
                .find(|v| v.name == name)
                .map(|v| v.value.clone())
                .unwrap()
        };
        let slskd = value(&made.env, "MELETE_GLUETUN_CONTROL_KEY");
        let melete = value(&made.settings, "MELETE_VPN_KEY");
        assert_ne!(slskd, melete);
        for key in [&slskd, &melete] {
            assert_eq!(key.len(), 22);
            assert!(
                key.chars()
                    .all(|c| c.is_ascii_alphanumeric() && !"0OIl".contains(c))
            );
        }
        assert_eq!(
            value(&made.env, "MELETE_GLUETUN_PROXY_PASSWORD"),
            value(&made.settings, "MELETE_PROXY_PASSWORD")
        );
        let roles = &made.files[0].text;
        assert!(!roles.contains("apikey = \"\""), "every key filled in");
        let slskd_at = roles.find("name = \"slskd\"").unwrap();
        let melete_at = roles.find("name = \"melete\"").unwrap();
        let key_at = |key: &str| roles.find(&format!("apikey = \"{key}\"")).unwrap();
        assert!(slskd_at < key_at(&slskd) && key_at(&slskd) < melete_at);
        assert!(melete_at < key_at(&melete));
        // Only the keys change.
        assert_eq!(
            roles.replace(&slskd, "").replace(&melete, ""),
            ROLES_EXAMPLE
        );
    }
}
