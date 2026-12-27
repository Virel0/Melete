//! Dry run for one direct Tailscale device. Addresses are data, never destinations.
//! This neither configures the network nor establishes a user's identity.

mod daemon;

use super::*;
use std::net::{IpAddr, SocketAddr};

use crate::ways_in::{Part, WaysIn};
use axum::Extension;
use axum::extract::{ConnectInfo, rejection::JsonRejection};
use axum::http::header;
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
    device: IpAddr,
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

fn evaluate(ways: &WaysIn, peer: IpAddr, server: IpAddr, check: Check) -> Result<Value, ApiError> {
    let Check {
        device,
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
    let rule = (!trusted).then(|| format!("{name} {device} {parts}{limit}"));
    Ok(json!({
        "server": SocketAddr::new(server,port).to_string(),
        "same_peer": peer.to_canonical() == device,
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
    if !device_ip(input.device)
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
        daemon::find(input.device).await.ok_or_else(|| ApiError::new(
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
    let result = evaluate(&ways, peer.ip(), server, input)?;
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
