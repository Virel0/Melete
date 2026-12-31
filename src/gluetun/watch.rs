//! Keeping an eye on the VPN: every few minutes Melete asks Gluetun's control server how the
//! tunnel is, the way an admin opening its page does, and nothing else is asked. Down for
//! several checks in a row, or not answering, is a problem under System and an alert, and so is
//! coming back an alert; a change of country and a forwarded port that's gone are notes. One an
//! admin stopped from Melete is left alone, since they know. One that runs without knowing its
//! public address may be set not to look it up, so that's a problem only while slskd, which
//! waits for that address before it signs in, is away or signed out.
//!
//! Once a check for leaks ([`super::leaks`]) has found the household's own address, a tunnel that
//! comes out there is a problem at once.
//!
//! What's known is kept in memory only, and an alert never holds an address.

use std::net::IpAddr;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;

use super::leaks::same_household;
use super::{Client, State, Trouble};
use crate::admin_health::{Finding, Level};
use crate::db::unix_now;

/// How often Gluetun is asked.
pub const EVERY: Duration = Duration::from_secs(180);
/// How many checks in a row must go wrong before it counts: a tunnel that reconnects, or a
/// container that restarts, is back sooner.
const IN_A_ROW: u32 = 3;
/// What's said while slskd waits for a tunnel that doesn't know its public address.
pub const SLSKD_WAITS: &str = "slskd is waiting for the VPN: Gluetun is running but doesn't know its public address. Restart the VPN";
/// How long a change of country is worth a note.
const MOVED_FOR: i64 = 24 * 3600;

/// What the checks have found since Melete started, or since the VPN was set up.
#[derive(Debug, Default)]
struct Watched {
    /// The control server asked; another one starts this over.
    base: String,
    /// The latest check, and what was wrong with it.
    latest: Option<(i64, Option<String>)>,
    /// Checks in a row that went wrong, and when the first of them was.
    wrong: Option<(u32, i64)>,
    /// Whether it came out at the household's own address at the latest check.
    exposed: bool,
    /// Whether it ran without a public address at the latest check, and whether slskd was away
    /// or signed out then.
    no_address: bool,
    slskd_waits: bool,
    /// Whether an admin stopped it from Melete.
    stopped_here: bool,
    /// The country last seen, and the latest move from one to another.
    country: Option<String>,
    moved: Option<(String, String, i64)>,
    /// Whether it has had an address, and a forwarded port, since it was last started.
    had_address: bool,
    had_port: bool,
    /// Checks in a row without the forwarded port it had, and when the first of them was.
    no_port: Option<(u32, i64)>,
    /// The household's own addresses, once a check for leaks found them ([`super::leaks`]).
    household: Vec<IpAddr>,
}

/// What's wrong with a VPN that counts as down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// It's stopped, or not connected.
    Down,
    /// It couldn't be asked, so it may be up.
    Unknown,
    /// It's up, and comes out at the household's own address.
    Exposed,
    /// It runs without knowing its public address, and slskd waits for that.
    NoAddress,
}

/// The VPN going down or coming back, for admins to be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Down {
        why: String,
        how: How,
    },
    /// Back after being down since `since`.
    Back {
        since: i64,
    },
}

/// The latest check, for the VPN's card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Checked {
    /// When it was (Unix seconds); null before the first one.
    pub at: Option<i64>,
    /// What was wrong, in plain words; null when all was well.
    pub trouble: Option<String>,
}

/// One more check that went wrong, from `now` if it's the first.
fn again(before: Option<(u32, i64)>, now: i64) -> (u32, i64) {
    before.map_or((1, now), |(times, since)| (times.saturating_add(1), since))
}

/// Since when, once it has gone wrong often enough to count.
fn counts(wrong: Option<(u32, i64)>) -> Option<i64> {
    wrong
        .filter(|(times, _)| *times >= IN_A_ROW)
        .map(|(_, since)| since)
}

impl Watched {
    /// Takes in what a check found; answers whether the VPN went down or came back with it.
    fn take(&mut self, found: Result<State, Trouble>, now: i64) -> Option<Change> {
        let exposed = self.comes_out_at_home(&found);
        self.no_address = matches!(&found, Ok(s) if s.running && s.public_ip.is_none());
        let waits = self.no_address && self.slskd_waits;
        let why = match &found {
            Err(trouble) => Some(trouble.to_string()),
            Ok(_) if exposed => Some(
                "It's on, but comes out at your own address, so it isn't hiding anything."
                    .to_owned(),
            ),
            // They know, and starting it again is theirs to do.
            Ok(state) if !state.running && self.stopped_here => None,
            Ok(state) if !state.running => Some("It's stopped.".to_owned()),
            Ok(_) if waits => Some(format!("{SLSKD_WAITS}.")),
            // Gluetun says its VPN runs while it's still trying to connect, but has no address
            // for it then. One that never had one may be set not to look it up.
            Ok(state) if state.public_ip.is_none() && self.had_address => {
                Some("It's on, but it isn't connected.".to_owned())
            }
            Ok(_) => None,
        };
        self.latest = Some((now, why.clone()));
        let was = counts(self.wrong);
        if let Some(why) = why {
            let (times, since) = again(self.wrong, now);
            // Nothing hidden is wrong at once: every minute of it shows the household.
            self.wrong = Some((if exposed { times.max(IN_A_ROW) } else { times }, since));
            let how = match &found {
                Err(_) => How::Unknown,
                Ok(_) if exposed => How::Exposed,
                Ok(_) if waits => How::NoAddress,
                Ok(_) => How::Down,
            };
            // One already told of as down is told of again when it's worse than that.
            let news = was.is_none() || (exposed && !self.exposed);
            self.exposed = exposed;
            return (news && counts(self.wrong).is_some()).then_some(Change::Down { why, how });
        }
        self.wrong = None;
        self.exposed = false;
        if let Ok(state) = found.as_ref()
            && state.running
        {
            self.note(state, now);
        }
        was.map(|since| Change::Back { since })
    }

    /// Whether a running tunnel comes out at an address known to be the household's.
    fn comes_out_at_home(&self, found: &Result<State, Trouble>) -> bool {
        let Ok(state) = found else { return false };
        let at = state.public_ip.as_deref().and_then(|ip| ip.parse().ok());
        state.running
            && at.is_some_and(|at| self.household.iter().any(|own| same_household(*own, at)))
    }

    /// Notes where a running tunnel comes out, and its forwarded port.
    fn note(&mut self, state: &State, now: i64) {
        self.had_address |= state.public_ip.is_some();
        if let Some(country) = &state.country
            && let Some(before) = self.country.replace(country.clone())
            && before != *country
        {
            self.moved = Some((before, country.clone(), now));
        }
        if state.forwarded_port.is_some() {
            self.had_port = true;
            self.no_port = None;
        } else if self.had_port {
            self.no_port = Some(again(self.no_port, now));
        }
    }

    /// An admin started, stopped or restarted it: what's known of the tunnel before that no
    /// longer says anything about it.
    fn steered(&mut self, stopped: bool) {
        *self = Watched {
            base: std::mem::take(&mut self.base),
            latest: self.latest.take(),
            stopped_here: stopped,
            household: std::mem::take(&mut self.household),
            ..Watched::default()
        };
    }

    fn findings(&self, now: i64) -> Vec<Finding> {
        let minutes = |since: i64| (now - since).max(0) / 60;
        let finding = |level, code, message| Finding {
            level,
            code,
            message,
            count: 0,
            id: None,
        };
        let mut found = Vec::new();
        if let Some(since) = counts(self.wrong) {
            let why = self
                .latest
                .as_ref()
                .and_then(|(_, why)| why.as_deref())
                .unwrap_or_default();
            found.push(finding(
                Level::Problem,
                "vpn_down",
                format!(
                    "The VPN hasn't been right for {} min. {why} {}",
                    minutes(since),
                    self::meaning(self.exposed)
                ),
            ));
        }
        if let Some((from, to, at)) = &self.moved
            && now - at < MOVED_FOR
        {
            found.push(finding(
                Level::Note,
                "vpn_moved",
                format!(
                    "The VPN comes out in {to} now; it was {from} until {} min ago.",
                    minutes(*at)
                ),
            ));
        }
        if let Some(since) = counts(self.no_port) {
            found.push(finding(
                Level::Note,
                "vpn_port_gone",
                format!(
                    "The VPN's forwarded port has been gone for {} min. Downloads from Soulseek still work, but fewer people can reach yours. Restarting the VPN usually brings one back.",
                    minutes(since)
                ),
            ));
        }
        found
    }
}

/// What a VPN that isn't right means for what uses it.
pub fn meaning(exposed: bool) -> &'static str {
    if exposed {
        "Stop what uses it (Soulseek, the trailer downloader) until that's put right in Gluetun's settings."
    } else {
        "What goes through it waits while it's down, and nothing goes direct."
    }
}

static WATCHED: LazyLock<Mutex<Watched>> = LazyLock::new(Mutex::default);

fn watched() -> std::sync::MutexGuard<'static, Watched> {
    WATCHED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An admin started, stopped or restarted the VPN from Melete.
pub fn steered(stopped: bool) {
    watched().steered(stopped);
}

/// Takes in the household's own addresses, for the checks from now on to compare with. None
/// found leaves the ones known.
pub fn household_is(own: &[IpAddr]) {
    if !own.is_empty() {
        watched().household = own.to_vec();
    }
}

/// The latest check.
pub fn checked() -> Checked {
    watched()
        .latest
        .clone()
        .map_or_else(Checked::default, |(at, trouble)| Checked {
            at: Some(at),
            trouble,
        })
}

/// Whether the tunnel ran without knowing its public address at the latest check.
pub fn without_address() -> bool {
    watched().no_address
}

/// What System says of the VPN: problems, then notes.
pub fn findings() -> Vec<Finding> {
    watched().findings(unix_now())
}

/// Asks how the VPN is as the settings now stand, once, and takes it in; nothing without it set
/// up.
async fn check(pool: &SqlitePool, known: &Mutex<Watched>) -> anyhow::Result<Option<Change>> {
    let settings = crate::settings::load(pool).await?;
    let Some(vpn) = settings.vpn else {
        *known.lock().unwrap_or_else(PoisonError::into_inner) = Watched::default();
        return Ok(None);
    };
    let found = Client::new(&vpn.url, vpn.key.clone())?.state().await;
    let unknown = matches!(&found, Ok(s) if s.running && s.public_ip.is_none());
    let slskd_waits = unknown && slskd_away(settings.slskd.as_ref()).await?;
    let mut watched = known.lock().unwrap_or_else(PoisonError::into_inner);
    if watched.base != vpn.url {
        *watched = Watched {
            base: vpn.url,
            household: std::mem::take(&mut watched.household),
            ..Watched::default()
        };
    }
    watched.slskd_waits = slskd_waits;
    Ok(watched.take(found, unix_now()))
}

/// Whether slskd is set up but doesn't answer, or answers and isn't signed in to Soulseek. One
/// that turns the key away is up, and that's told of elsewhere.
async fn slskd_away(slskd: Option<&crate::config::Slskd>) -> anyhow::Result<bool> {
    let Some(slskd) = slskd else { return Ok(false) };
    let client = crate::slskd::Client::new(&slskd.url, slskd.api_key.clone())?;
    Ok(match client.status().await {
        Ok(status) => !status.signed_in,
        Err(err) => !err.is::<crate::slskd::TurnedDown>(),
    })
}

/// Checks the VPN every few minutes for as long as the server runs, and tells admins when it
/// goes down or comes back.
pub async fn run(pool: SqlitePool) {
    loop {
        match check(&pool, &WATCHED).await {
            Ok(None) => {}
            Ok(Some(change)) => {
                match &change {
                    Change::Down { why, .. } => tracing::warn!(why, "the VPN is down"),
                    Change::Back { .. } => tracing::info!("the VPN is back"),
                }
                let alert = crate::alerts::Alert::vpn(&change, unix_now());
                crate::alerts::send(&pool, &alert).await;
            }
            Err(err) => tracing::warn!(error = format!("{err:#}"), "couldn't check the VPN"),
        }
        tokio::time::sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests;
