//! Settings kept in the database that count only while something only `.env` gives is there:
//! HTTPS's PROXY protocol needs HTTPS (`MELETE_TLS_BIND`, which compose.tls.yaml sets). Set in
//! `.env`, such a setting is read as it is, and Melete refuses to start without what it needs;
//! kept here, it's ignored until then, so taking a compose file out of `COMPOSE_FILE` never
//! leaves Melete unable to start with no page left to change it. System status says so.

use super::*;
use crate::admin_health::{Finding, Level};

/// A stored setting, what it needs from the environment, and how to say so.
struct Needing {
    name: &'static str,
    /// The variable it needs set.
    needs: &'static str,
    /// The service it's set on, by key.
    service: &'static str,
    /// What it's waiting for, as a sentence says it.
    waiting_for: &'static str,
}

const NEEDING: &[Needing] = &[Needing {
    name: "MELETE_TLS_PROXY_PROTOCOL",
    needs: "MELETE_TLS_BIND",
    service: "https",
    waiting_for: "HTTPS is on (compose.tls.yaml, with MELETE_TLS_PORT in .env)",
}];

/// Whether a value stored for `name` is ignored now: what it needs isn't in the environment.
pub(super) fn ignored(name: &str, env: &(dyn Fn(&str) -> Option<String> + Sync)) -> bool {
    NEEDING
        .iter()
        .any(|n| n.name == name && env(n.needs).is_none_or(|v| v.trim().is_empty()))
}

/// The stored settings ignored now, the environment being silent on them.
fn ignored_now<'a>(
    stored: &'a HashMap<String, String>,
    env: &'a (dyn Fn(&str) -> Option<String> + Sync),
) -> impl Iterator<Item = &'static Needing> + 'a {
    NEEDING.iter().filter(move |n| {
        stored.get(n.name).is_some_and(|v| !v.trim().is_empty())
            && env(n.name).is_none_or(|v| v.trim().is_empty())
            && ignored(n.name, env)
    })
}

/// Warns of each stored setting ignored now, by name only.
pub(super) fn warn_ignored(
    stored: &HashMap<String, String>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) {
    for n in ignored_now(stored, env) {
        tracing::warn!(
            setting = n.name,
            needs = n.needs,
            "a setting kept in Settings is ignored until {}",
            n.waiting_for
        );
    }
}

/// A note for each stored setting ignored now, for System status.
pub async fn ignored_findings(pool: &SqlitePool) -> sqlx::Result<Vec<Finding>> {
    let stored = stored(pool).await?;
    let env = |name: &str| std::env::var(name).ok();
    Ok(findings(&stored, &env))
}

fn findings(
    stored: &HashMap<String, String>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Vec<Finding> {
    ignored_now(stored, env)
        .map(|n| {
            let service = SERVICES.iter().find(|s| s.key == n.service);
            let field = service.and_then(|s| s.fields.iter().find(|f| f.name == n.name));
            let (page, label) = match (service, field) {
                (Some(s), Some(f)) => (s.name, f.label),
                _ => ("Outside services", n.name),
            };
            Finding {
                level: Level::Note,
                code: "setting_ignored",
                message: format!(
                    "{label} ({}) is set in Settings but ignored until {}. Turn it off under Outside services, {page}, if it isn't wanted.",
                    n.name, n.waiting_for
                ),
                count: 1,
                id: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_on() -> HashMap<String, String> {
        [("MELETE_TLS_PROXY_PROTOCOL".to_owned(), "on".to_owned())].into()
    }

    #[test]
    fn a_stored_setting_waiting_for_https_is_a_note() {
        let off = |_: &str| None;
        let notes = findings(&stored_on(), &off);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].code, "setting_ignored");
        assert_eq!(notes[0].level, Level::Note);
        assert!(
            notes[0].message.starts_with(
                "Client addresses from the passthrough (MELETE_TLS_PROXY_PROTOCOL) is set in Settings but ignored until HTTPS is on"
            ),
            "{}",
            notes[0].message
        );
        assert!(notes[0].message.contains("Outside services, HTTPS"));
        // With HTTPS on, or the setting off or given by .env, there's nothing to say.
        let https = |name: &str| (name == "MELETE_TLS_BIND").then(|| "0.0.0.0:8443".to_owned());
        assert!(findings(&stored_on(), &https).is_empty());
        assert!(findings(&HashMap::new(), &off).is_empty());
        let from_env = |name: &str| (name == "MELETE_TLS_PROXY_PROTOCOL").then(|| "on".to_owned());
        assert!(findings(&stored_on(), &from_env).is_empty());
    }
}
