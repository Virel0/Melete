//! Why slskd didn't do what Melete asked, in words an admin can act on.

/// Said when slskd can't reach Soulseek.
const SIGNED_OUT: &str = "slskd isn't signed in to Soulseek; is its VPN up?";

/// slskd answered but turned the key away: one it doesn't know, or one whose role is too low.
/// Says which, and the role the key needs.
#[derive(Debug)]
pub struct TurnedDown(pub(super) String);

impl std::fmt::Display for TurnedDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TurnedDown {}

/// Why slskd didn't do what Melete asked (`asked`), in words an admin can act on.
pub(super) fn turned_down(status: reqwest::StatusCode, asked: &str) -> anyhow::Error {
    match status {
        reqwest::StatusCode::UNAUTHORIZED => {
            TurnedDown(format!("slskd refused the API key ({status})")).into()
        }
        reqwest::StatusCode::FORBIDDEN => TurnedDown(format!(
            "slskd won't let this key {asked} ({status}); Melete's key needs slskd's ReadWrite role"
        ))
        .into(),
        status => anyhow::anyhow!("slskd answered {status} when asked to {asked}"),
    }
}

/// A request that didn't get an answer, without its URL. slskd shares the VPN's network and
/// starts once that knows its address, so one that's waiting for it doesn't answer.
pub(super) fn failed(err: reqwest::Error) -> anyhow::Error {
    if crate::gluetun::watch::without_address() {
        return anyhow::anyhow!(crate::gluetun::watch::SLSKD_WAITS);
    }
    anyhow::anyhow!("slskd: {}", crate::proxy::said(err))
}

/// Why slskd isn't signed in, as far as is known.
pub(super) fn signed_out() -> anyhow::Error {
    anyhow::anyhow!(if crate::gluetun::watch::without_address() {
        crate::gluetun::watch::SLSKD_WAITS
    } else {
        SIGNED_OUT
    })
}
