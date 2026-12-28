//! Devices that say who is signing in: that person is shown them, wherever they're signed in,
//! and lets them in or turns them away without typing the code. Only a device asking from home
//! is offered (the caller decides), only a few at once, and one turned away silences its
//! address for a while, so nobody can wear a person down into approving.

use serde::Serialize;

use super::*;

/// Devices shown to one person at once; more still get in by their code being typed.
const MAX_OFFERED: usize = 3;
/// How long nothing from an address is shown to a user who refused a device there.
const SILENCED: Duration = HOUR;

/// A device waiting for the user it named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Waiting {
    /// The code it shows, to compare with the one on its screen, and to approve or refuse it by.
    pub code: String,
    /// The name it gave.
    pub device_name: String,
    /// Where it asked from.
    pub address: String,
    /// When it asked, in Unix seconds.
    pub asked_at: i64,
    /// When its code runs out, in Unix seconds.
    pub expires_at: i64,
}

impl QuickConnect {
    /// Shows the device showing `code` to `user_id`, whom it named; not when they've refused one
    /// from its address lately, or enough wait for them already. Shown, it can be approved as if
    /// they'd looked its code up.
    pub fn offer(&self, code: &str, user_id: i64) {
        self.offer_at(code, user_id, Instant::now());
    }

    fn offer_at(&self, code: &str, user_id: i64, now: Instant) {
        let mut pending = self.pending.lock().expect("no holder panics");
        let offered = pending
            .values()
            .filter(|p| p.offered_to == Some(user_id) && p.waits(now))
            .count();
        if offered >= MAX_OFFERED {
            return;
        }
        let Some(entry) = pending.values_mut().find(|p| p.code == code) else {
            return;
        };
        let mut refused = self.refused.lock().expect("no holder panics");
        refused.retain(|_, at| now.duration_since(*at) < SILENCED);
        if refused.contains_key(&(user_id, address_group(&entry.address))) {
            return;
        }
        entry.offered_to = Some(user_id);
        entry.seen_by.push(user_id);
    }

    /// The devices waiting for `user_id`, newest first.
    pub fn waiting_for(&self, user_id: i64) -> Vec<Waiting> {
        self.waiting_at(user_id, Instant::now())
    }

    fn waiting_at(&self, user_id: i64, now: Instant) -> Vec<Waiting> {
        let pending = self.pending.lock().expect("no holder panics");
        let mut waiting: Vec<(Instant, Waiting)> = pending
            .values()
            .filter(|p| p.offered_to == Some(user_id) && p.waits(now))
            .map(|p| {
                let waiting = Waiting {
                    code: p.code.clone(),
                    device_name: p.device_name.clone(),
                    address: p.address.clone(),
                    asked_at: p.asked_at,
                    expires_at: p.asked_at + LIFETIME.as_secs() as i64,
                };
                (p.created, waiting)
            })
            .collect();
        waiting.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
        waiting.into_iter().map(|(_, w)| w).collect()
    }

    /// Turns the device showing `code` away: its code is gone, and nothing more from its address
    /// is shown to `user_id` for an hour. The device's name; None when no code waiting is that
    /// one, or this user was neither shown it nor looked it up.
    pub fn refuse(&self, code: &str, user_id: i64) -> Option<String> {
        self.refuse_at(code, user_id, Instant::now())
    }

    fn refuse_at(&self, code: &str, user_id: i64, now: Instant) -> Option<String> {
        let code = normalize(code)?;
        let mut pending = self.pending.lock().expect("no holder panics");
        let key = pending
            .iter()
            .find(|(_, p)| p.code == code && p.waits(now) && p.seen_by.contains(&user_id))
            .map(|(key, _)| key.clone())?;
        let gone = pending.remove(&key)?;
        self.refused
            .lock()
            .expect("no holder panics")
            .insert((user_id, address_group(&gone.address)), now);
        Some(gone.device_name)
    }
}

impl Pending {
    /// Whether it can still be approved.
    fn waits(&self, now: Instant) -> bool {
        self.expires > now && self.approved_by.is_none()
    }
}

#[cfg(test)]
mod tests;
