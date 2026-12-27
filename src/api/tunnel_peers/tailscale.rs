//! Dry run for one direct Tailscale device. Addresses are data, never destinations.
//! This neither configures the network nor establishes a user's identity.

mod daemon;

use super::*;
use std::net::{IpAddr, SocketAddr};

use crate::ways_in::{ClientAddr, Part, WaysIn};
use axum::Extension;
use axum::extract::{ConnectInfo, rejection::JsonRejection};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Access {
    Music,
    Video,
    Both,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Check {
    server: String,
    device: Option<IpAddr>,
    #[serde(default)]
    this_device: bool,
    port: u16,
    access: Access,
    video_mbps: u16,
    #[serde(default)]
    local_status: bool,
}

// See Tailscale's reserved addresses table in docs/REMOTE-ACCESS.md.
// A matching address alone says nothing about membership or reachability.
fn device_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            matches!(ip.octets(), [100, 64..=127, _, _])
                && !matches!(
                    ip.octets(),
                    [100, 100, 0 | 100, _] | [100, 115, 92 | 93, _] | [100, 101, 102, 103]
                )
        }
        IpAddr::V6(ip) => {
            matches!(ip.segments(), [0xfd7a, 0x115c, 0xa1e0, ..])
                && !matches!(ip.segments(), [_, _, _, 0, 0, 0, 0, 0 | 0x53])
        }
    }
}

// The access guard matches network rules against ConnectInfo. Forwarding
// hints can disqualify that address, but never supply a replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Connection {
    TailnetRange,
    Loopback,
    Proxy,
    Forwarded,
    Other,
}

fn connection(
    ways: &WaysIn,
    peer: IpAddr,
    client: Option<IpAddr>,
    headers: &HeaderMap,
) -> Connection {
    if ways.proxies.iter().any(|net| net.contains(peer)) {
        return Connection::Proxy;
    }
    if peer.is_loopback() {
        return Connection::Loopback;
    }
    if client.is_some_and(|ip| ip.to_canonical() != peer)
        || headers.keys().any(|name| {
            let name = name.as_str();
            matches!(name, "forwarded" | "via" | "x-real-ip" | "cf-connecting-ip")
                || name.starts_with("x-forwarded-")
                || name.starts_with("tailscale-")
        })
    {
        return Connection::Forwarded;
    }
    if device_ip(peer) {
        Connection::TailnetRange
    } else {
        Connection::Other
    }
}

fn selected(input: &Check, peer: IpAddr, via: Connection) -> Result<IpAddr, ApiError> {
    match (input.device, input.this_device) {
        (Some(ip), false) => Ok(ip),
        (None, true) => {
            let why = match via {
                Connection::TailnetRange => return Ok(peer),
                Connection::Loopback => {
                    "Melete sees a local connection. A container or userspace tunnel may hide the device. Enter its IP manually to preview a direct connection."
                }
                Connection::Proxy | Connection::Forwarded => {
                    "The connection may be forwarded. Use a direct connection or enter the device IP manually. A rule for the proxy could affect many devices."
                }
                Connection::Other => {
                    "The connection is outside the supported device ranges. Connect through Tailscale or enter a device IP manually."
                }
            };
            Err(ApiError::new(StatusCode::CONFLICT, why))
        }
        _ => Err(bad_request("Enter one device IP or choose this device.")),
    }
}

fn evaluate(
    ways: &WaysIn,
    peer: IpAddr,
    via: Connection,
    server: IpAddr,
    device: IpAddr,
    check: Check,
) -> Result<Value, ApiError> {
    let Check {
        port,
        access,
        video_mbps,
        ..
    } = check;
    if !device_ip(server)
        || !device_ip(device)
        || server == device
        || server.is_ipv4() != device.is_ipv4()
    {
        return Err(bad_request(
            "Use two different Tailscale device IPs, both IPv4 or both IPv6.",
        ));
    }
    let parts = match access {
        Access::Music => "music",
        Access::Video => "video",
        Access::Both => "video,music",
    };
    let limit = if video_mbps == 0 {
        String::new()
    } else {
        format!(" max={video_mbps}M")
    };
    let trusted = ways.proxies.iter().any(|net| net.contains(device));
    let opens = ways.opens(device);
    let current: Vec<_> = [
        (Part::Music, "music"),
        (Part::Video, "video"),
        (Part::Requests, "requests"),
        (Part::Party, "party"),
        (Part::Admin, "admin"),
    ]
    .into_iter()
    .filter_map(|(part, label)| opens.has(part).then_some(label))
    .collect();
    let existing = ways.ways.as_deref().unwrap_or_default();
    let matched = existing
        .iter()
        .any(|w| w.nets.iter().any(|net| net.contains(device)));
    let names: std::collections::HashSet<_> =
        existing.iter().map(|way| way.name.as_str()).collect();
    let name = (1..=names.len() + 1)
        .map(|n| format!("tailscale-{n}"))
        .find(|name| !names.contains(name.as_str()))
        .ok_or_else(|| bad_request("No free rule name"))?;
    let same = peer == device;
    let rule = (!trusted && (!same || via == Connection::TailnetRange))
        .then(|| format!("{name} {device} {parts}{limit}"));
    Ok(json!({
        "server": SocketAddr::new(server,port).to_string(),
        "same_peer": same,
        "connection": via,
        "unrestricted": ways.ways.is_none(),
        "matched": matched,
        "trusted_proxy": trusted,
        "current_parts": current,
        "max_bitrate": ways.video_limit(device).0,
        "rule": rule
    }))
}

fn with_status(mut result: Value, status: Option<&str>) -> Value {
    if status.is_some_and(|s| s != "running_match") {
        result["rule"] = Value::Null;
    }
    result["local_status"] = json!(status);
    result
}

/// Check only a validated address pair and omit suggestions when the requested
/// server check fails. Reading local status requires a separate explicit choice.
pub(super) async fn check(
    ways: Option<Extension<Arc<WaysIn>>>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    client: Option<Extension<ClientAddr>>,
    headers: HeaderMap,
    body: Result<Json<Check>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(input) =
        body.map_err(|_| bad_request("Check both Tailscale IPs, port, access and video limit."))?;
    let (Some(Extension(ways)), Some(Extension(ConnectInfo(peer)))) = (ways, peer) else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "The active ways in are unavailable here.",
        ));
    };
    let peer = peer.ip().to_canonical();
    let via = connection(
        &ways,
        peer,
        client.map(|Extension(ClientAddr(ip))| ip),
        &headers,
    );
    let device = selected(&input, peer, via)?;
    if !device_ip(device)
        || input.port == 0
        || input.video_mbps > 200
        || (matches!(input.access, Access::Music) && input.video_mbps != 0)
    {
        return Err(bad_request(
            "Check the device IP, port, access and video limit.",
        ));
    }
    let automatic = input.server == "auto" && input.local_status;
    let server = if automatic {
        daemon::find(device).await.ok_or_else(|| ApiError::new(
            StatusCode::CONFLICT,
            "Could not find one running Tailscale address for this device's IP version. Check the local CLI setup or enter the server IP manually.",
        ))?
    } else {
        input
            .server
            .parse()
            .map_err(|_| bad_request("Enter the server IP or enable the local Tailscale check."))?
    };
    let local = input.local_status;
    let result = evaluate(&ways, peer, via, server, device, input)?;
    let status = if automatic {
        Some("running_match")
    } else if local {
        Some(daemon::check(server).await)
    } else {
        None
    };
    let result = with_status(result, status);
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(result)).into_response())
}

#[cfg(test)]
mod tests;
