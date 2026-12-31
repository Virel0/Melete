//! Melete's own firewall: while an admin has it on, Melete connects only to the addresses they
//! allowed, each for one purpose. Everything else is refused before its name is looked up, and
//! kept in memory for the admin to allow. Off unless turned on.
//!
//! It holds wherever Melete opens a connection of its own: every request of the HTTP clients in
//! [`crate::proxy`] and every redirect they follow, the proxy itself (Melete's own setting's or
//! the environment's), the download server's SFTP,
//! the alerts' mail server, and the nameservers asked during a certificate's DNS challenge. The
//! rules are read when Melete starts, before it can contact anything, and a failure to read them
//! stops it there.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use sha2::{Digest, Sha256};
use sqlx::{SqliteConnection, SqlitePool};

use crate::db::unix_now;
use crate::outgoing::Purpose;
use crate::proxy::Unreachable;

pub mod known;

#[cfg(test)]
mod tests;

/// What stands for the alerts' webhook where its host would be shown: the host alone can tell
/// whose it is.
pub const WEBHOOK: &str = "webhook";

/// What may be contacted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub on: bool,
    /// Each purpose's hosts as they're kept: see [`kept`].
    allowed: BTreeSet<(Purpose, String)>,
}

impl Rules {
    /// Whether `host` is allowed for `purpose`, on or not.
    pub fn allows(&self, purpose: Purpose, host: &str) -> bool {
        let host = kept(purpose, host);
        self.allowed
            .range((purpose, String::new())..)
            .take_while(|(of, _)| *of == purpose)
            .any(|(_, pattern)| covers(pattern, &host))
    }

    /// The hosts allowed for each purpose, as they're kept.
    pub fn allowed(&self) -> impl Iterator<Item = (Purpose, &str)> {
        self.allowed.iter().map(|(p, host)| (*p, host.as_str()))
    }
}

/// Whether `pattern`, a host or `*.name`, covers `host`: `*.name` covers every name under it,
/// not itself.
fn covers(pattern: &str, host: &str) -> bool {
    pattern == host
        || pattern
            .strip_prefix('*')
            .is_some_and(|end| end.len() < host.len() && host.ends_with(end))
}

/// `host` as the rules keep it: an address in its usual form without brackets, a name in lower
/// case, and the webhook's only as its SHA-256.
fn kept(purpose: Purpose, host: &str) -> String {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let host = match bare.parse::<IpAddr>() {
        Ok(ip) => ip.to_string(),
        Err(_) => host.to_ascii_lowercase(),
    };
    match purpose {
        Purpose::Webhook => Sha256::digest(format!("webhook {host}"))
            .iter()
            .fold(String::from("sha256:"), |all, b| all + &format!("{b:02x}")),
        _ => host,
    }
}

/// A host an admin gives, as a request's address would name it: a name, an IP address, or `*.`
/// and a name of at least two parts. None when it isn't one, or holds more than that (a scheme,
/// a port, a path).
pub fn host(given: &str) -> Option<String> {
    if let Some(name) = given.strip_prefix("*.") {
        let name = host(name)?;
        let named = name.contains('.') && !name.starts_with('*') && name.parse::<IpAddr>().is_err();
        return named.then(|| format!("*.{name}"));
    }
    let bare = given.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<Ipv6Addr>() {
        return Some(ip.to_string());
    }
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    if given.is_empty() || given.len() > 253 || !given.chars().all(plain) {
        return None;
    }
    let url = reqwest::Url::parse(&format!("http://{given}/")).ok()?;
    url.host_str().map(str::to_owned)
}

/// Where rules in use are held.
type InUse = Arc<RwLock<Arc<Rules>>>;

static RULES: LazyLock<InUse> = LazyLock::new(InUse::default);

#[cfg(test)]
tokio::task_local! {
    /// A test's own rules, in place of the server's, so tests running together don't share them.
    static TESTING: InUse;
}

fn in_use() -> InUse {
    #[cfg(test)]
    if let Ok(rules) = TESTING.try_with(Arc::clone) {
        return rules;
    }
    RULES.clone()
}

/// The rules in use.
pub fn rules() -> Arc<Rules> {
    in_use().read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn install(rules: Rules, to: &InUse) {
    *to.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(rules);
}

/// How often an address was refused, and when last (Unix seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Refusals {
    pub times: u64,
    pub last: i64,
}

/// How many refused addresses are remembered.
const MOST_REFUSED: usize = 500;

/// The addresses refused since the server started, the webhook's named [`WEBHOOK`].
static REFUSED: Mutex<BTreeMap<(Purpose, String), Refusals>> = Mutex::new(BTreeMap::new());

fn refused_lock() -> std::sync::MutexGuard<'static, BTreeMap<(Purpose, String), Refusals>> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner())
}

/// What's been refused, those allowed since left out.
pub fn refused() -> Vec<(Purpose, String, Refusals)> {
    refused_lock()
        .iter()
        .map(|((purpose, host), refusals)| (*purpose, host.clone(), *refusals))
        .collect()
}

/// `host` as it's shown to admins.
pub fn shown(purpose: Purpose, host: &str) -> String {
    match purpose {
        Purpose::Webhook => WEBHOOK.to_owned(),
        _ => kept(purpose, host),
    }
}

/// Whether Melete may contact `host` for `purpose` now. One refused is remembered.
///
/// # Errors
///
/// [`Unreachable::NotAllowed`] when the firewall is on and doesn't allow it.
pub fn check(purpose: Purpose, host: &str) -> Result<(), Unreachable> {
    let rules = rules();
    if !rules.on || rules.allows(purpose, host) {
        return Ok(());
    }
    let now = unix_now();
    let named = (purpose, shown(purpose, host));
    let mut refused = refused_lock();
    if refused.len() >= MOST_REFUSED && !refused.contains_key(&named) {
        let oldest = refused.iter().min_by_key(|(_, r)| r.last);
        if let Some(oldest) = oldest.map(|(named, _)| named.clone()) {
            refused.remove(&oldest);
        }
    }
    let one = refused.entry(named).or_default();
    one.times += 1;
    one.last = now;
    Err(Unreachable::NotAllowed)
}

/// The rules as `db` holds them. A purpose this version doesn't know allows nothing.
async fn read(db: &mut SqliteConnection) -> sqlx::Result<Rules> {
    let on = sqlx::query_scalar("SELECT enabled FROM firewall WHERE id = 1")
        .fetch_one(&mut *db)
        .await?;
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT purpose, host FROM firewall_allowed")
        .fetch_all(db)
        .await?;
    let allowed = rows
        .into_iter()
        .filter_map(|(key, host)| Some((Purpose::of(&key)?, host)))
        .collect();
    Ok(Rules { on, allowed })
}

/// Puts the rules `pool` holds in use.
///
/// # Errors
///
/// When they can't be read; nothing may be contacted then, as it isn't known what's allowed.
pub async fn load(pool: &SqlitePool) -> sqlx::Result<()> {
    let mut db = pool.acquire().await?;
    install(read(&mut db).await?, &in_use());
    Ok(())
}

/// [`load`] for a database only read, and maybe older than the firewall, which it then hasn't.
///
/// # Errors
///
/// As [`load`].
pub async fn load_existing(pool: &SqlitePool) -> sqlx::Result<()> {
    let there: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'firewall')",
    )
    .fetch_one(pool)
    .await?;
    match there {
        true => load(pool).await,
        false => Ok(()),
    }
}

/// What an admin changes.
#[derive(Debug, Default)]
pub struct Change {
    pub on: Option<bool>,
    /// Hosts as [`host`] gives them; the webhook's own host for the webhook.
    pub allow: Vec<(Purpose, String)>,
    /// Hosts as they're shown: [`WEBHOOK`] takes away every webhook's.
    pub forbid: Vec<(Purpose, String)>,
}

/// One change at a time, so the rules in use are the latest saved.
static CHANGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Saves `change` and puts it in use. What's under way carries on; every new connection and
/// request goes by the new rules.
///
/// # Errors
///
/// When it can't be saved; the rules in use then stay.
pub async fn change(pool: &SqlitePool, change: Change) -> anyhow::Result<()> {
    // On a task of its own: a caller that hangs up can't leave it saved but not in use.
    tokio::spawn(save(pool.clone(), change, in_use())).await??;
    Ok(())
}

async fn save(pool: SqlitePool, change: Change, to: InUse) -> sqlx::Result<()> {
    let _one = CHANGING.lock().await;
    let mut tx = pool.begin().await?;
    if let Some(on) = change.on {
        sqlx::query(
            "INSERT INTO firewall (id, enabled) VALUES (1, ?)
             ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled",
        )
        .bind(on)
        .execute(&mut *tx)
        .await?;
    }
    for (purpose, host) in &change.forbid {
        let all = *purpose == Purpose::Webhook;
        sqlx::query("DELETE FROM firewall_allowed WHERE purpose = ? AND (host = ? OR ?)")
            .bind(purpose.key())
            .bind(host)
            .bind(all)
            .execute(&mut *tx)
            .await?;
    }
    for (purpose, host) in &change.allow {
        sqlx::query(
            "INSERT INTO firewall_allowed (purpose, host, added_at) VALUES (?, ?, ?)
             ON CONFLICT (purpose, host) DO NOTHING",
        )
        .bind(purpose.key())
        .bind(kept(*purpose, host))
        .bind(unix_now())
        .execute(&mut *tx)
        .await?;
    }
    let rules = read(&mut tx).await?;
    tx.commit().await?;
    refused_lock().retain(|(purpose, host), _| match purpose {
        Purpose::Webhook => !change.allow.iter().any(|(p, _)| p == purpose),
        _ => !rules.allows(*purpose, host),
    });
    install(rules, &to);
    Ok(())
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Runs `test` with the firewall on and only `allowed` let through.
    pub async fn allowing<F: Future>(allowed: &[(Purpose, &str)], test: F) -> F::Output {
        let allowed = allowed.iter().map(|(p, host)| (*p, kept(*p, host)));
        let rules = Rules {
            on: true,
            allowed: allowed.collect(),
        };
        let rules = Arc::new(RwLock::new(Arc::new(rules)));
        TESTING.scope(rules, test).await
    }

    /// Runs `test` with rules of its own to change, off to begin with.
    pub async fn alone<F: Future>(test: F) -> F::Output {
        TESTING.scope(InUse::default(), test).await
    }

    /// How often `host` was refused for `purpose`.
    pub fn times(purpose: Purpose, host: &str) -> u64 {
        refused_lock()
            .get(&(purpose, shown(purpose, host)))
            .map_or(0, |r| r.times)
    }
}
