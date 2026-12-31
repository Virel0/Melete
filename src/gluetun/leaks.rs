//! Whether the VPN hides the server, asked when an admin presses Check for leaks and never by
//! itself. ipify is asked which address it sees, once directly and once through the VPN's proxy,
//! and Mullvad's DNS check which servers look names up through it. They see an address asking,
//! and for the DNS check a random word made for it; nothing else goes with either.
//!
//! The household's own address is compared here and handed to the regular check
//! ([`super::watch`]) to compare with, in memory alone: it's never stored, logged or answered.

use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::proxy::Http;

/// How long each may take to answer.
const LIMIT: Duration = Duration::from_secs(15);
/// The most servers looking names up that are named.
const NAMED: usize = 8;

/// Who's asked.
pub struct Asked {
    /// Answers with the caller's IPv4 address and nothing else.
    pub ipv4: String,
    /// The same over IPv6.
    pub ipv6: String,
    /// Answers which servers looked its name up, given a name of its own each time.
    pub dns: String,
}

impl Asked {
    /// ipify, and Mullvad's DNS check at a name nobody has looked up before.
    ///
    /// # Errors
    ///
    /// When the system has no randomness for the name.
    pub fn fresh() -> anyhow::Result<Asked> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random)
            .map_err(|e| anyhow::anyhow!("no randomness available: {e}"))?;
        let word: String = random.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Asked {
            ipv4: crate::proxy::ECHO.into(),
            ipv6: "https://api6.ipify.org".into(),
            dns: format!("https://{word}.dnsleak.am.i.mullvad.net/"),
        })
    }
}

/// How it turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// What goes through the VPN comes out somewhere else than the household.
    Hidden,
    /// It comes out at the household's own address, or names are looked up from there.
    Exposed,
    /// Too little answered to say.
    Unsure,
}

/// A server that looks names up for what goes through the VPN.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolver {
    /// Who runs it.
    pub organization: String,
    /// Where it is.
    pub country: String,
}

/// What a check found, for the admin who asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub verdict: Verdict,
    /// What it means, in plain words.
    pub message: String,
    /// The addresses seen through the VPN; null when nothing gets out that way, and when it's
    /// the household's own.
    pub ipv4: Option<IpAddr>,
    pub ipv6: Option<IpAddr>,
    /// Who looks names up through it; empty when that couldn't be found out.
    pub resolvers: Vec<Resolver>,
}

#[derive(Debug, Clone, Deserialize)]
struct Server {
    ip: IpAddr,
    #[serde(default)]
    organization: String,
    #[serde(default)]
    country: String,
}

/// What each answered, before it's compared. An address is None when there was no answer.
#[derive(Debug, Default)]
struct Answers {
    own: Vec<IpAddr>,
    ipv4: Option<IpAddr>,
    ipv6: Option<IpAddr>,
    servers: Vec<Server>,
}

/// Whether two addresses are of one household: the same, or IPv6 in the same /64.
pub(super) fn same_household(a: IpAddr, b: IpAddr) -> bool {
    match (a, b) {
        (IpAddr::V6(a), IpAddr::V6(b)) => a.segments()[..4] == b.segments()[..4],
        _ => a == b,
    }
}

/// Asks everyone, directly and through the proxy in use, and says what came of it. `shown` is
/// the address Gluetun gives for its tunnel.
///
/// # Errors
///
/// When an HTTP client can't be made.
pub async fn check(asked: &Asked, shown: Option<&str>) -> anyhow::Result<Report> {
    let client = |through| {
        Http::through(crate::outgoing::Purpose::LeakCheck, through, |b| {
            b.timeout(LIMIT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("melete/", env!("CARGO_PKG_VERSION")))
        })
    };
    let (direct, tunnel) = (client(false)?, client(true)?);
    let (own4, own6, ipv4, ipv6, servers) = tokio::join!(
        address(&direct, &asked.ipv4),
        address(&direct, &asked.ipv6),
        address(&tunnel, &asked.ipv4),
        address(&tunnel, &asked.ipv6),
        servers(&tunnel, &asked.dns),
    );
    let answers = Answers {
        own: own4.into_iter().chain(own6).collect(),
        ipv4,
        ipv6,
        servers,
    };
    super::watch::household_is(&answers.own);
    Ok(judge(answers, shown.and_then(|s| s.parse().ok())))
}

async fn address(http: &Http, at: &str) -> Option<IpAddr> {
    let answer = http.get(at).send().await.ok()?;
    let answer = answer.error_for_status().ok()?;
    answer.text().await.ok()?.trim().parse().ok()
}

async fn servers(http: &Http, at: &str) -> Vec<Server> {
    let asking = http.get(at).header("accept", "application/json").send();
    let Ok(answer) = asking.await.and_then(|a| a.error_for_status()) else {
        return Vec::new();
    };
    answer.json().await.unwrap_or_default()
}

fn judge(answers: Answers, shown: Option<IpAddr>) -> Report {
    let Answers {
        own,
        ipv4,
        ipv6,
        servers,
    } = answers;
    let at_home = |ip: &IpAddr| own.iter().any(|o| same_household(*o, *ip));
    let seen: Vec<IpAddr> = ipv4.into_iter().chain(ipv6).collect();
    let names_from_home = servers.iter().any(|s| at_home(&s.ip));
    let mut resolvers: Vec<Resolver> = Vec::new();
    for server in &servers {
        let resolver = Resolver {
            organization: server.organization.clone(),
            country: server.country.clone(),
        };
        if !resolvers.contains(&resolver) && resolvers.len() < NAMED {
            resolvers.push(resolver);
        }
    }
    let list = |ips: &[IpAddr]| {
        let said: Vec<String> = ips.iter().map(IpAddr::to_string).collect();
        said.join(" and ")
    };
    let mut said = Vec::new();
    let verdict = if seen.iter().any(at_home) {
        said.push(
            "What goes through the VPN comes out at your own address, so it isn't hiding anything. Stop what uses it, and check Gluetun's settings.".to_owned(),
        );
        Verdict::Exposed
    } else if seen.is_empty() {
        said.push("Nothing answered through the VPN's proxy, so there's nothing to compare. Check that it's set under Outside services, Proxy, and try again.".to_owned());
        Verdict::Unsure
    } else if own.is_empty() {
        said.push(format!(
            "What goes through the VPN comes out at {}, but your own address couldn't be found to compare it with.",
            list(&seen)
        ));
        Verdict::Unsure
    } else {
        said.push(format!(
            "What goes through the VPN comes out at {}, not at your own address.",
            list(&seen)
        ));
        Verdict::Hidden
    };
    if verdict == Verdict::Hidden && ipv6.is_none() {
        said.push("Nothing gets out over IPv6.".to_owned());
    }
    if let Some(shown) = shown
        && !seen.is_empty()
        && verdict != Verdict::Exposed
        && !seen.iter().any(|ip| same_household(*ip, shown))
    {
        said.push("That isn't where Gluetun's own tunnel comes out, so the proxy set may not be Gluetun's.".to_owned());
    }
    let verdict = if names_from_home && verdict != Verdict::Exposed {
        said.push(
            "But names are looked up from your own address, which tells your internet provider what's asked for. Check the DNS in Gluetun's settings.".to_owned(),
        );
        Verdict::Exposed
    } else {
        if resolvers.is_empty() {
            said.push("Who looks names up through it couldn't be found out.".to_owned());
        } else if !names_from_home {
            said.push("If your internet provider is among those who look names up, it can see what's asked for: check the DNS in Gluetun's settings.".to_owned());
        }
        verdict
    };
    let shown_if_not_home = |ip: Option<IpAddr>| ip.filter(|ip| !at_home(ip));
    Report {
        verdict,
        message: said.join(" "),
        ipv4: shown_if_not_home(ipv4),
        ipv6: shown_if_not_home(ipv6),
        resolvers,
    }
}

#[cfg(test)]
mod tests;
