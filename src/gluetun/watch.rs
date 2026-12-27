//! Keeping an eye on the VPN: every few minutes Melete asks Gluetun's control server how the
//! tunnel is, the way an admin opening its page does, and nothing else is asked. Down for
//! several checks in a row, or not answering, is a problem under System and an alert, and so is
//! coming back an alert; a change of country and a forwarded port that's gone are notes. One an
//! admin stopped from Melete is left alone, since they know.
//!
//! What's known is kept in memory only, and an alert never holds the VPN's address.

use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;

use super::{Client, State, Trouble};
use crate::admin_health::{Finding, Level};
use crate::db::unix_now;

/// How often Gluetun is asked.
pub const EVERY: Duration = Duration::from_secs(180);
/// How many checks in a row must go wrong before it counts: a tunnel that reconnects, or a
/// container that restarts, is back sooner.
const IN_A_ROW: u32 = 3;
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
}

/// The VPN going down or coming back, for admins to be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Down {
        why: String,
        /// It couldn't be asked, so it may be up.
        unknown: bool,
    },
    /// Back after being down since `since`.
    Back { since: i64 },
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
        let why = match &found {
            Err(trouble) => Some(trouble.to_string()),
            // They know, and starting it again is theirs to do.
            Ok(state) if !state.running && self.stopped_here => None,
            Ok(state) if !state.running => Some("It's stopped.".to_owned()),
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
            self.wrong = Some(again(self.wrong, now));
            let unknown = found.is_err();
            return (was.is_none() && counts(self.wrong).is_some())
                .then_some(Change::Down { why, unknown });
        }
        self.wrong = None;
        if let Ok(state) = found.as_ref()
            && state.running
        {
            self.note(state, now);
        }
        was.map(|since| Change::Back { since })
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
                    "The VPN hasn't been right for {} min. {why} What goes through it waits while it's down, and nothing goes direct.",
                    minutes(since)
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

static WATCHED: LazyLock<Mutex<Watched>> = LazyLock::new(Mutex::default);

fn watched() -> std::sync::MutexGuard<'static, Watched> {
    WATCHED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An admin started, stopped or restarted the VPN from Melete.
pub fn steered(stopped: bool) {
    watched().steered(stopped);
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

/// What System says of the VPN: problems, then notes.
pub fn findings() -> Vec<Finding> {
    watched().findings(unix_now())
}

/// Asks how the VPN is as the settings now stand, once, and takes it in; nothing without it set
/// up.
async fn check(pool: &SqlitePool, known: &Mutex<Watched>) -> anyhow::Result<Option<Change>> {
    let Some(vpn) = crate::settings::load(pool).await?.vpn else {
        *known.lock().unwrap_or_else(PoisonError::into_inner) = Watched::default();
        return Ok(None);
    };
    let found = Client::new(&vpn.url, vpn.key.clone())?.state().await;
    let mut watched = known.lock().unwrap_or_else(PoisonError::into_inner);
    if watched.base != vpn.url {
        *watched = Watched {
            base: vpn.url,
            ..Watched::default()
        };
    }
    Ok(watched.take(found, unix_now()))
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
