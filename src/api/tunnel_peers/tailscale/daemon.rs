//! Ask a trusted local CLI for status without peers. No request data goes to
//! the process. Return only a fixed diagnosis or one requested server address.
use std::net::IpAddr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;

const MAX_BYTES: u64 = 128 * 1024;
static CHECK: Semaphore = Semaphore::const_new(1);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyPeers {}

#[derive(serde::Deserialize)]
struct Status {
    #[serde(rename = "BackendState")]
    backend: String,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<IpAddr>>,
    // Reject a CLI that ignores --peers=false. Never fall back to full status.
    #[serde(rename = "Peer")]
    _peers: Option<EmptyPeers>,
}

// Treat unknown daemon states as unavailable. Only these fixed labels can
// reach the manual check or choose a message for automatic discovery.
fn state(status: &Status) -> &'static str {
    match status.backend.as_str() {
        "Running" if status.addresses.as_ref().is_none_or(Vec::is_empty) => "running_unassigned",
        "Running" => "running",
        "Starting" => "starting",
        "NeedsLogin" => "sign_in",
        "NeedsMachineAuth" => "approval",
        "Stopped" => "stopped",
        _ => "unavailable",
    }
}

fn classify(status: Status, server: IpAddr) -> Option<&'static str> {
    match state(&status) {
        "running" if status.addresses.unwrap_or_default().contains(&server) => {
            Some("running_match")
        }
        "running" => Some("running_mismatch"),
        "unavailable" => None,
        label => Some(label),
    }
}

async fn inspect(program: &Path) -> Option<Status> {
    let mut child = Command::new(program)
        .args(["status", "--json", "--peers=false"])
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let count = child
        .stdout
        .take()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if count as u64 > MAX_BYTES || !child.wait().await.ok()?.success() {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

async fn read(program: Option<&Path>, limit: Duration) -> Result<Status, &'static str> {
    let Some(program) = program.filter(|p| p.is_absolute()) else {
        return Err("disabled");
    };
    let Ok(_guard) = CHECK.try_acquire() else {
        return Err("busy");
    };
    tokio::time::timeout(limit, inspect(program))
        .await
        .ok()
        .flatten()
        .ok_or("unavailable")
}

async fn diagnose(program: Option<&Path>, server: IpAddr, limit: Duration) -> &'static str {
    match read(program, limit).await {
        Ok(status) => classify(status, server).unwrap_or("unavailable"),
        Err(label) => label,
    }
}

// Select by family, never by list order. Reuse the preview's address rules
// and refuse ambiguous results rather than guessing which interface to use.
fn select(status: Status, device: IpAddr) -> Option<IpAddr> {
    if status.backend != "Running" {
        return None;
    }
    let mut family = status
        .addresses?
        .into_iter()
        .filter(|ip| ip.is_ipv4() == device.is_ipv4());
    let server = family.next()?;
    (family.next().is_none() && super::device_ip(server) && server != device).then_some(server)
}

fn address(status: Result<Status, &'static str>, device: IpAddr) -> Result<IpAddr, &'static str> {
    let label = match status {
        Ok(status) if state(&status) == "running" => {
            return select(status, device).ok_or(
                "Could not find one eligible server address for this device’s IP version. Check the device IP or enter the server IP manually.",
            );
        }
        Ok(status) => state(&status),
        Err(label) => label,
    };
    Err(match label {
        "disabled" => {
            "Local checks are off. Set MELETE_TAILSCALE_CLI to the absolute program path and restart Melete, or enter the server IP with the local check off."
        }
        "busy" => "Another local check is running. Try again shortly.",
        "running_unassigned" => {
            "Tailscale is running without an assigned IP. Check the server’s Tailscale settings."
        }
        "stopped" => "Tailscale is stopped. Start it on the server and check again.",
        "starting" => "Tailscale is starting. Check again shortly.",
        "sign_in" => "Sign in to Tailscale on the server and check again.",
        "approval" => "Ask your tailnet administrator to approve this server.",
        _ => {
            "Local status is unavailable. Check the program, permissions and Tailscale daemon on the server."
        }
    })
}

pub(super) async fn find(device: IpAddr) -> Result<IpAddr, &'static str> {
    let program = std::env::var_os("MELETE_TAILSCALE_CLI");
    let status = read(program.as_deref().map(Path::new), Duration::from_secs(2)).await;
    address(status, device)
}

/// Read the administrator-configured executable only for a requested check.
pub(super) async fn check(server: IpAddr) -> &'static str {
    let program = std::env::var_os("MELETE_TAILSCALE_CLI");
    diagnose(
        program.as_deref().map(Path::new),
        server,
        Duration::from_secs(2),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classify(bytes: &[u8], server: IpAddr) -> Option<&'static str> {
        super::classify(serde_json::from_slice(bytes).ok()?, server)
    }

    #[test]
    fn discovery_returns_only_a_unique_running_server_of_the_requested_family() {
        let run = |state: &str, addresses: &[&str], device: &str| {
            let data = serde_json::json!({"BackendState": state, "TailscaleIPs": addresses, "Self":{"HostName":"hidden"}});
            select(
                serde_json::from_value(data).unwrap(),
                device.parse().unwrap(),
            )
        };
        let v4 = "100.84.7.1";
        let v6 = "fd7a:115c:a1e0::1";
        let client = "100.84.7.2";
        assert_eq!(run("Running", &[v6, v4], client), v4.parse().ok());
        assert_eq!(
            run("Running", &[v4, v6], "fd7a:115c:a1e0::2"),
            v6.parse().ok()
        );
        for state in ["Starting", "Stopped", "NeedsLogin", "unknown"] {
            assert_eq!(run(state, &[v4], client), None);
        }
        for invalid in [
            &[][..],
            &[v6],
            &[v4, "100.84.7.3"],
            &[client],
            &["127.0.0.1"],
            &["100.100.100.100"],
        ] {
            assert_eq!(run("Running", invalid, client), None);
        }
    }

    #[test]
    fn failed_discovery_explains_the_next_step_without_returning_local_data() {
        let device = "100.84.7.2".parse().unwrap();
        let run = |backend: &str, addresses: &[&str]| {
            let data = serde_json::json!({
                "BackendState":backend, "TailscaleIPs":addresses,
                "Self":{"HostName":"private"}, "AuthURL":"private"
            });
            address(Ok(serde_json::from_value(data).unwrap()), device)
        };
        let server = "100.84.7.1";
        assert_eq!(run("Running", &[server]), Ok(server.parse().unwrap()));
        for (backend, hint) in [
            ("Starting", "starting"),
            ("Stopped", "stopped"),
            ("NeedsLogin", "Sign in"),
            ("NeedsMachineAuth", "approve"),
            ("private", "unavailable"),
        ] {
            let message = run(backend, &[server]).unwrap_err();
            assert!(message.contains(hint));
            assert!(!message.contains("private") && !message.contains(server));
        }
        assert!(
            run("Running", &[])
                .unwrap_err()
                .contains("without an assigned IP")
        );
        for ips in [
            &[server, "100.84.7.3"][..],
            &["100.84.7.2"],
            &["fd7a:115c:a1e0::1"],
        ] {
            let message = run("Running", ips).unwrap_err();
            assert!(message.contains("manually"));
            assert!(ips.iter().all(|ip| !message.contains(ip)));
        }
        for (label, hint) in [
            ("busy", "shortly"),
            ("disabled", "MELETE_TAILSCALE_CLI"),
            ("private", "unavailable"),
        ] {
            let message = address(Err(label), device).unwrap_err();
            assert!(message.contains(hint) && !message.contains("private"));
        }
    }

    #[test]
    fn only_the_local_address_counts_and_no_identity_or_error_text_escapes() {
        let server = "100.84.7.1".parse().unwrap();
        let report = br#"{"BackendState":"Running","TailscaleIPs":["100.84.7.1","fd7a:115c:a1e0::1"],"Self":{"HostName":"secret"},"AuthURL":"private","Peer":null}"#;
        assert_eq!(classify(report, server), Some("running_match"));
        assert_eq!(
            classify(report, "fd7a:115c:a1e0::1".parse().unwrap()),
            Some("running_match")
        );
        assert_eq!(
            classify(report, "100.84.7.2".parse().unwrap()),
            Some("running_mismatch")
        );
        for (state, want) in [
            ("Running", "running_unassigned"),
            ("Starting", "starting"),
            ("Stopped", "stopped"),
            ("NeedsLogin", "sign_in"),
            ("NeedsMachineAuth", "approval"),
        ] {
            let data = serde_json::json!({"BackendState":state,"TailscaleIPs":null,"Peer":{}});
            assert_eq!(classify(data.to_string().as_bytes(), server), Some(want));
        }
        for invalid in [
            r#"{"BackendState":"Running","TailscaleIPs":["not-an-ip"]}"#,
            r#"{"BackendState":"Running","Peer":{"secret":{}}}"#,
            r#"{"BackendState":"private error"}"#,
            "private",
        ] {
            assert!(classify(invalid.as_bytes(), server).is_none());
        }
    }

    #[tokio::test]
    async fn an_explicit_local_program_has_fixed_arguments_and_bounded_output_and_time() {
        use std::os::unix::fs::PermissionsExt;
        let server = "100.84.7.1".parse().unwrap();
        let limit = Duration::from_secs(2);
        assert_eq!(diagnose(None, server, limit).await, "disabled");
        assert_eq!(
            diagnose(Some(Path::new("tailscale")), server, limit).await,
            "disabled"
        );

        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("fake tailscale");
        let script = |text: &str| {
            std::fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        script(
            r#"
            test "$#" = 3 && test "$1" = status && test "$2" = --json && test "$3" = --peers=false || exit 1
            test -z "$HOME" && test -z "$CARGO_HOME" && test "$PWD" = / || exit 1
            echo 'secret' >&2
            echo '{"BackendState":"Running","TailscaleIPs":["100.84.7.1"]}'
        "#,
        );
        assert_eq!(diagnose(Some(&file), server, limit).await, "running_match");
        let busy = CHECK.try_acquire().unwrap();
        assert_eq!(diagnose(Some(&file), server, limit).await, "busy");
        drop(busy);
        script(r#"echo '{"BackendState":"Running","TailscaleIPs":["100.84.7.1"]}'; exit 1"#);
        assert_eq!(diagnose(Some(&file), server, limit).await, "unavailable");
        script(r#"echo '{"BackendState":"Starting"}'; printf '%140000s' ' '"#);
        assert_eq!(diagnose(Some(&file), server, limit).await, "unavailable");
        script("exec /bin/sleep 5");
        let short = diagnose(Some(&file), server, Duration::from_millis(50));
        assert_eq!(
            tokio::time::timeout(limit, short).await.unwrap(),
            "unavailable"
        );
    }
}
