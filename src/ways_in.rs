//! Ways in: which parts of Melete each way of reaching it opens,
//! told apart by the address a connection comes from. A household might reach Melete at home,
//! over its own WireGuard, and through a reverse proxy on a VPS (Caddy or nginx, tunnelled
//! home over WireGuard), and open only music and requests through the VPS. The ways and what
//! each opens are the admin's to set (`MELETE_WAYS_IN`); without them every address reaches
//! everything, as before. With them, an address in none of them reaches nothing.
//!
//! The web page goes through every way there is, but a way that opens watch parties alone (for
//! guests, who never sign in) serves the guests' page and only its files, and answers anything
//! else with a bare 404. Signing in, one's own account and the household's page go through
//! every way that opens any of video, music, requests or admin. The rest is video, music,
//! requests or admin. A route nothing here names counts as admin, so a
//! new one is shut rather than left open.
//!
//! Behind a reverse proxy every client arrives from the proxy's address. A proxy that's
//! trusted (`MELETE_TRUSTED_PROXIES`) may say who the client is (`X-Forwarded-For`), for
//! sign-in limits and the log; no one else may. The way in is always the proxy's own.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

mod proxied;

/// What a request reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The page at `/`, and the files a watch party guest's page loads: through every way,
    /// guests' too.
    Always,
    /// Signing in and out, one's own account, live updates and the household's page: through
    /// every way that opens any of video, music, requests or admin, so not through a way that
    /// opens watch parties alone, where no one signs in.
    Account,
    /// Movies and series: browsing, playing, streaming; and books and comics, for now.
    Video,
    /// The music library, and Aoide's sync and the rest.
    Music,
    /// Asking for things and following them, playlist imports.
    Requests,
    /// Settings, Wanted, users, approvals: what admins do.
    Admin,
    /// A watch party's guests: their routes (`/api/v1/party/…`) and their stream links, and
    /// nothing else. A way opening only this lets guests in without opening the household's.
    Party,
}

impl Part {
    fn named(name: &str) -> Option<Part> {
        Some(match name {
            "video" => Part::Video,
            "music" => Part::Music,
            "requests" => Part::Requests,
            "admin" => Part::Admin,
            "party" => Part::Party,
            _ => return None,
        })
    }
}

/// What a request for `path` reaches; a guest link's address (`/g/…`) is the page, as `/` is.
pub fn part(path: &str) -> Part {
    if path == "/" || path.starts_with("/g/") || crate::api::web::for_guests(path) {
        return Part::Always;
    }
    // The household's page: its scripts and styles go where signing in does.
    if path.starts_with("/web/") {
        return Part::Account;
    }
    if path.starts_with("/aoide/") {
        return Part::Music;
    }
    let Some(api) = path.strip_prefix("/api/v1/") else {
        return Part::Admin;
    };
    let first = api.split('/').next().unwrap_or_default();
    // A guest's stream link, told by its own prefix: their stream, subtitles, previews, HLS.
    let second = api.split('/').nth(1).unwrap_or_default();
    if matches!(first, "stream" | "hls") && second.starts_with("mls_g") {
        return Part::Party;
    }
    match first {
        "party" => Part::Party,
        // The event stream carries only what the way opens (`Opens`).
        "health" | "openapi.json" | "auth" | "events" => Part::Account,
        // It measures the way in itself, whichever app asks.
        "speedtest" => Part::Account,
        "me" if api.starts_with("me/continue")
            || api.starts_with("me/progress")
            || api.starts_with("me/next-up")
            || api.starts_with("me/favourites")
            || api.starts_with("me/skip-filler") =>
        {
            Part::Video
        }
        "me" => Part::Account,
        // One's own devices on Melete's own tunnel, like one's own sessions and keys.
        "tunnel" if api.starts_with("tunnel/devices") => Part::Account,
        "users" if api == "users/directory" => Part::Account,
        // People's pictures go wherever their names do.
        "users" if api.ends_with("/avatar") => Part::Account,
        "avatars" => Part::Account,
        "movies" | "series"
            if api.ends_with("/match")
                || api.ends_with("/order")
                || api.ends_with("/orders")
                || api.ends_with("/rescan")
                || api.ends_with("styled-subtitles") =>
        {
            Part::Admin
        }
        "files" if api.ends_with("/wrong") || api.ends_with("/styled-subtitles") => Part::Admin,
        "movies" | "series" | "artwork" | "calendar" | "files" | "stream" | "hls" | "browse"
        | "discover" | "items" | "people" | "collections" | "offline" | "home"
        | "watch-parties" | "parties" | "books" | "koreader" => Part::Video,
        "music"
            if api.starts_with("music/profiles")
                || api.starts_with("music/transitions/summary") =>
        {
            Part::Admin
        }
        "music" | "playlists" | "smart-playlists" => Part::Music,
        // Whether AI is on: a flag, read by music and video apps alike.
        "ai" if api == "ai" => Part::Account,
        // Music filters and mixes by description, and the models devices keep for them.
        "ai" if api.starts_with("ai/music/") || api.starts_with("ai/device") => Part::Music,
        // Finding movies and series by describing them.
        "ai" => Part::Video,
        "requests"
            if api.starts_with("requests/settings")
                || api.ends_with("/approve")
                || api.ends_with("/decline")
                || api.ends_with("/reopen") =>
        {
            Part::Admin
        }
        "requests" => Part::Requests,
        _ => Part::Admin,
    }
}

/// An address, or a range of them: "192.168.0.0/24", "10.20.0.1", "fd00::/8".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    addr: IpAddr,
    prefix: u8,
}

impl Net {
    /// An address or a range, as an admin writes it.
    ///
    /// # Errors
    /// What's wrong with `text`, worded for the admin who wrote it.
    pub fn parse(text: &str) -> Result<Net, String> {
        let (addr, prefix) = match text.split_once('/') {
            Some((addr, prefix)) => (addr, Some(prefix)),
            None => (text, None),
        };
        let addr: IpAddr = addr
            .parse()
            .map_err(|_| format!("{text:?} isn't an address or a range like 192.168.0.0/24"))?;
        let most = if addr.is_ipv4() { 32 } else { 128 };
        let prefix =
            match prefix {
                None => most,
                Some(p) => p.parse::<u8>().ok().filter(|p| *p <= most).ok_or_else(|| {
                    format!("{text:?} has a range size that doesn't fit its address")
                })?,
            };
        Ok(Net { addr, prefix })
    }

    /// Whether `ip` is in the range. An IPv4 address written as IPv6 counts as IPv4.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let bits = |a: IpAddr| -> u128 {
            match a {
                IpAddr::V4(v4) => u128::from(u32::from(v4)),
                IpAddr::V6(v6) => u128::from(v6),
            }
        };
        let ip = ip.to_canonical();
        if ip.is_ipv4() != self.addr.is_ipv4() {
            return false;
        }
        let width = if ip.is_ipv4() { 32 } else { 128 };
        if self.prefix == 0 {
            return true;
        }
        let shift = width - u32::from(self.prefix);
        (bits(ip) >> shift) == (bits(self.addr) >> shift)
    }
}

/// One way in: its name, the addresses it comes from, and what it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    /// The way's name, as the admin gave it.
    pub name: String,
    /// The addresses connections through it come from.
    pub nets: Vec<Net>,
    /// None for everything.
    pub parts: Option<Vec<Part>>,
    /// The most bits per second a video may take through it; None for no limit.
    pub max_bitrate: Option<i64>,
}

impl Way {
    fn opens(&self, part: Part) -> bool {
        opened(self.parts.as_deref(), part)
    }
}

/// The household's own parts: a way that opens any of them opens signing in too.
const HOUSEHOLD: [Part; 4] = [Part::Video, Part::Music, Part::Requests, Part::Admin];

/// Whether a way that opens `parts` (None for everything) opens `part`.
fn opened(parts: Option<&[Part]>, part: Part) -> bool {
    match part {
        Part::Always => true,
        Part::Account => parts.is_none_or(|parts| parts.iter().any(|p| HOUSEHOLD.contains(p))),
        _ => parts.is_none_or(|parts| parts.contains(&part)),
    }
}

/// The ways in, as `MELETE_WAYS_IN` lists them: separated by ";", each a name, its addresses
/// (comma-separated), what it opens (comma-separated: video, music, requests, admin, or all),
/// and optionally the most a video may take through it, in bits per second with k, M or G:
/// "home 192.168.0.0/24 all; vps 10.20.0.1 video,music max=8M".
pub fn parse_ways(text: &str) -> Result<Vec<Way>, String> {
    let mut ways: Vec<Way> = Vec::new();
    for entry in text.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let fields: Vec<&str> = entry.split_whitespace().collect();
        let (name, nets, parts, limit) = match fields[..] {
            [name, nets, parts] => (name, nets, parts, None),
            [name, nets, parts, limit] => (name, nets, parts, Some(limit)),
            _ => {
                return Err(format!(
                    "{entry:?} should be a name, its addresses and what it opens, like \"vps 10.20.0.1 music,requests\", and optionally a video limit like max=8M"
                ));
            }
        };
        let max_bitrate = limit.map(parse_limit).transpose()?;
        if ways.iter().any(|w| w.name == name) {
            return Err(format!("the way in {name:?} is listed twice"));
        }
        let nets = nets
            .split(',')
            .map(Net::parse)
            .collect::<Result<Vec<_>, _>>()?;
        let parts = if parts == "all" {
            None
        } else {
            Some(
                parts
                    .split(',')
                    .map(|p| {
                        Part::named(p).ok_or_else(|| {
                            format!("{p:?} isn't something a way in opens: video, music, requests, admin or all")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        };
        ways.push(Way {
            name: name.to_owned(),
            nets,
            parts,
            max_bitrate,
        });
    }
    Ok(ways)
}

/// A way's video limit as an admin writes it, "max=8M": bits per second, with k (thousand), M
/// (million) or G (billion), from 100k to 200M, the range a conversion can be asked for.
fn parse_limit(text: &str) -> Result<i64, String> {
    let wrong = || {
        format!("{text:?} should be a video limit like max=8M (bits per second, with k, M or G)")
    };
    let value = text.strip_prefix("max=").ok_or_else(wrong)?;
    let (number, scale) = match value.char_indices().last() {
        Some((i, 'k' | 'K')) => (&value[..i], 1e3),
        Some((i, 'M')) => (&value[..i], 1e6),
        Some((i, 'G')) => (&value[..i], 1e9),
        _ => (value, 1.0),
    };
    let number: f64 = number.parse().map_err(|_| wrong())?;
    let bits = (number * scale).round();
    if !(100_000.0..=200_000_000.0).contains(&bits) {
        return Err(format!(
            "{text:?} is outside what a video can be held to: 100k to 200M bits per second"
        ));
    }
    Ok(bits as i64)
}

/// Addresses or ranges separated by commas, as `MELETE_TRUSTED_PROXIES` lists them.
pub fn parse_nets(text: &str) -> Result<Vec<Net>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(Net::parse)
        .collect()
}

/// The ways in and the proxies trusted to say who their clients are.
#[derive(Debug, Clone, Default)]
pub struct WaysIn {
    /// None when none are set: every address reaches everything.
    pub ways: Option<Vec<Way>>,
    /// Proxies trusted to say who their clients are (`X-Forwarded-For`); nobody else is.
    pub proxies: Vec<Net>,
}

/// What the way a request came in by opens, for a handler that serves several parts at once
/// (the event stream): None for everything.
#[derive(Debug, Clone, PartialEq)]
pub struct Opens(pub Option<Vec<Part>>);

impl Opens {
    /// Whether it opens `part`: the web page through every way, signing in through any way
    /// that opens a part of the household's.
    pub fn has(&self, part: Part) -> bool {
        opened(self.0.as_deref(), part)
    }
}

/// The most bits per second a video may take through the way a request came in by: None for
/// no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoLimit(pub Option<i64>);

/// Who the client of an HTTPS connection is (`crate::tls`): the client a trusted proxy's PROXY
/// header named, else the connection's own address. Put on the connection's requests by the
/// listener, so `X-Forwarded-For`, which on a connection passed through only the client could
/// have written, is never believed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProxiedClient(pub IpAddr);

/// The client's own address: the connection's, or what a trusted proxy says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientAddr(pub IpAddr);

impl WaysIn {
    /// Ways in that come from one address that isn't a trusted proxy: most likely a reverse
    /// proxy or tunnel whose clients then all share that address, for sign-in limits and caps
    /// alike. Each with the address.
    pub fn untrusted_single_hosts(&self) -> Vec<(String, IpAddr)> {
        let Some(ways) = &self.ways else {
            return Vec::new();
        };
        ways.iter()
            .flat_map(|w| w.nets.iter().map(move |n| (w, n)))
            .filter(|(_, n)| n.prefix == if n.addr.is_ipv4() { 32 } else { 128 })
            .filter(|(_, n)| !n.addr.is_loopback())
            .filter(|(_, n)| !self.proxies.iter().any(|p| p.contains(n.addr)))
            .map(|(w, n)| (w.name.clone(), n.addr))
            .collect()
    }

    /// Whether a connection from `peer` may reach `part`; why not, when it mayn't.
    pub fn allows(&self, peer: IpAddr, part: Part) -> Result<(), String> {
        let Some(ways) = &self.ways else {
            return Ok(());
        };
        // Inside the container itself: a check run with docker exec.
        if peer.to_canonical().is_loopback() {
            return Ok(());
        }
        match ways
            .iter()
            .find(|w| w.nets.iter().any(|n| n.contains(peer)))
        {
            Some(way) if way.opens(part) => Ok(()),
            Some(way) => Err(format!(
                "this isn't open through the way you came in ({})",
                way.name
            )),
            None => Err("this address isn't one of Melete's ways in".to_owned()),
        }
    }

    /// What a connection from `peer` may reach: everything when no ways are set or it's from
    /// inside the container, else what its way opens.
    pub fn opens(&self, peer: IpAddr) -> Opens {
        let Some(ways) = &self.ways else {
            return Opens(None);
        };
        if peer.to_canonical().is_loopback() {
            return Opens(None);
        }
        match ways
            .iter()
            .find(|w| w.nets.iter().any(|n| n.contains(peer)))
        {
            Some(way) => Opens(way.parts.clone()),
            None => Opens(Some(Vec::new())),
        }
    }

    /// Whether `peer` comes in by a way that opens watch parties and nothing of the household's.
    pub fn guests_only(&self, peer: IpAddr) -> bool {
        match self.opens(peer) {
            Opens(Some(parts)) => !parts.is_empty() && !opened(Some(&parts), Part::Account),
            Opens(None) => false,
        }
    }

    /// The video limit of the way a connection from `peer` comes in by; none from inside the
    /// container, or when no ways are set.
    pub fn video_limit(&self, peer: IpAddr) -> VideoLimit {
        let way = self
            .ways
            .as_ref()
            .filter(|_| !peer.to_canonical().is_loopback())
            .and_then(|ways| {
                ways.iter()
                    .find(|w| w.nets.iter().any(|n| n.contains(peer)))
            });
        VideoLimit(way.and_then(|w| w.max_bitrate))
    }

    /// Who the client is: a trusted proxy's word, the nearest address in `X-Forwarded-For`
    /// that isn't a trusted proxy too; else the connection's own address.
    pub fn client(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        let trusted = |ip: IpAddr| self.proxies.iter().any(|n| n.contains(ip));
        if !trusted(peer) {
            return peer;
        }
        let forwarded: Vec<&str> = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .collect();
        for hop in forwarded.iter().rev() {
            match hop.parse::<IpAddr>() {
                Ok(ip) if trusted(ip) => continue,
                Ok(ip) => return ip,
                // Garbled: nothing further along can be believed.
                Err(_) => return peer,
            }
        }
        peer
    }
}

/// Lets a request through when its way in opens what it asks for, noting who the client is.
pub async fn guard(
    State(ways): State<std::sync::Arc<WaysIn>>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip());
    let Some(peer) = peer else {
        // Only tests serve without addresses; with ways set, an unknown one is shut out.
        if ways.ways.is_some() {
            return refused("this address isn't one of Melete's ways in".into());
        }
        return next.run(request).await;
    };
    let part = part(request.uri().path());
    if let Err(why) = ways.allows(peer, part) {
        // Says which address Melete saw, so a setup can be checked; a stream link's secret
        // (or any other token in the path) is left out.
        let path = crate::diagnostics::scrub_text(request.uri().path());
        tracing::info!(%peer, path, why, "refused by the ways in");
        // A way for guests alone says nothing of what's behind it, not even its name.
        if ways.guests_only(peer) {
            return StatusCode::NOT_FOUND.into_response();
        }
        return refused(why);
    }
    let client = match request.extensions().get::<ProxiedClient>() {
        Some(ProxiedClient(client)) => *client,
        None => ways.client(peer, request.headers()),
    };
    request.extensions_mut().insert(ClientAddr(client));
    request.extensions_mut().insert(ways.opens(peer));
    request.extensions_mut().insert(ways.video_limit(peer));
    // For admin health, which notes the ways a trusted proxy opens the household's parts by.
    request.extensions_mut().insert(ways.clone());
    next.run(request).await
}

fn refused(why: String) -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(serde_json::json!({ "error": why })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use axum::routing::get;
    use axum::{Extension, Router};
    use tower::ServiceExt;

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn reads_addresses_and_ranges() {
        let home = Net::parse("192.168.0.0/24").unwrap();
        assert!(home.contains(ip("192.168.0.77")));
        assert!(!home.contains(ip("192.168.1.1")));
        // An IPv4 client as a dual-stack listener sees it.
        assert!(home.contains(ip("::ffff:192.168.0.77")));
        let one = Net::parse("10.20.0.1").unwrap();
        assert!(one.contains(ip("10.20.0.1")) && !one.contains(ip("10.20.0.2")));
        assert!(Net::parse("fd00::/8").unwrap().contains(ip("fd12::1")));
        assert!(!Net::parse("fd00::/8").unwrap().contains(ip("10.0.0.1")));
        assert!(Net::parse("0.0.0.0/0").unwrap().contains(ip("203.0.113.9")));
        assert!(Net::parse("10.0.0.0/33").is_err());
        assert!(Net::parse("melete.example").is_err());
    }

    #[test]
    fn reads_the_ways_in_as_the_admin_writes_them() {
        let ways =
            parse_ways("home 192.168.0.0/24,fd00::/8 all; vps 10.20.0.1 music,requests ;").unwrap();
        assert_eq!(ways.len(), 2);
        assert_eq!((ways[0].nets.len(), ways[0].parts.clone()), (2, None));
        assert_eq!(ways[1].parts, Some(vec![Part::Music, Part::Requests]));
        assert!(
            parse_ways("vps 10.20.0.1")
                .unwrap_err()
                .contains("a name, its addresses")
        );
        assert!(
            parse_ways("vps 10.20.0.1 games")
                .unwrap_err()
                .contains("\"games\" isn't")
        );
        assert!(
            parse_ways("a 10.0.0.1 all; a 10.0.0.2 all")
                .unwrap_err()
                .contains("listed twice")
        );
        assert!(
            parse_ways("a nowhere all")
                .unwrap_err()
                .contains("isn't an address")
        );
        assert_eq!(parse_ways(" ").unwrap(), []);
    }

    /// Every documented route falls in the part its tag says: a route added without one here
    /// would count as admin, and this would say so.
    #[test]
    fn every_documented_route_is_in_the_part_its_tag_says() {
        let spec: serde_json::Value =
            serde_json::from_str(include_str!("api/openapi.json")).unwrap();
        let mut checked = 0;
        for (path, operations) in spec["paths"].as_object().unwrap() {
            for (method, op) in operations.as_object().unwrap() {
                let tag = op["tags"][0].as_str().unwrap();
                let expected = match tag {
                    "System" | "Accounts" => Part::Account,
                    "Browse" | "Playback" | "Books" => Part::Video,
                    "Music" | "Aoide" => Part::Music,
                    "Requests" => Part::Requests,
                    "Admin" => Part::Admin,
                    "Party" => Part::Party,
                    other => panic!("{method} {path}: no part for the tag {other:?}"),
                };
                let concrete = path.replace("{", "x").replace("}", "");
                assert_eq!(part(&concrete), expected, "{method} {path} ({tag})");
                checked += 1;
            }
        }
        assert!(checked > 100);
        assert_eq!(part("/"), Part::Always);
        assert_eq!(part("/web/app.js"), Part::Account);
        assert_eq!(part("/web/guest.js"), Part::Always);
        // A guest link's address is the page, where `/` is.
        assert_eq!(part(&format!("/g/{}", "a1".repeat(16))), Part::Always);
        assert_eq!(part("/gx/else"), Part::Admin, "only the links' own prefix");
        assert_eq!(
            part("/somewhere/else"),
            Part::Admin,
            "an unknown route is shut"
        );
    }

    fn household() -> WaysIn {
        WaysIn {
            ways: Some(
                parse_ways("home 192.168.0.0/24 all; vps 10.20.0.1 music,requests").unwrap(),
            ),
            proxies: parse_nets("10.20.0.1").unwrap(),
        }
    }

    #[test]
    fn a_way_from_one_untrusted_address_is_pointed_out() {
        let mut ways = household();
        assert!(
            ways.untrusted_single_hosts().is_empty(),
            "the VPS is trusted"
        );
        ways.proxies.clear();
        assert_eq!(
            ways.untrusted_single_hosts(),
            [("vps".to_owned(), ip("10.20.0.1"))],
            "a range like home's isn't a proxy"
        );
        assert!(WaysIn::default().untrusted_single_hosts().is_empty());
    }

    #[test]
    fn a_way_for_guests_opens_their_party_and_nothing_of_the_household() {
        for guests in [
            "/api/v1/party",
            "/api/v1/party/join",
            "/api/v1/stream/mls_g0a1b/subtitles/s2",
            "/api/v1/stream/mls_g0a1b/trickplay/0.jpg",
            "/api/v1/hls/mls_g0a1b/main.m3u8",
        ] {
            assert_eq!(part(guests), Part::Party, "{guests}");
        }
        // A household device's link has no 'g': its hex never does.
        assert_eq!(part("/api/v1/stream/mls_0a1b"), Part::Video);
        assert_eq!(part("/api/v1/watch-parties"), Part::Video);
        assert_eq!(part("/api/v1/parties/1"), Part::Video);
        let ways = WaysIn {
            ways: Some(parse_ways("home 192.168.0.0/24 all; vps 10.20.0.1 party").unwrap()),
            proxies: Vec::new(),
        };
        let vps = ip("10.20.0.1");
        assert_eq!(ways.allows(vps, Part::Party), Ok(()));
        assert_eq!(ways.allows(vps, Part::Always), Ok(()));
        for shut in [Part::Video, Part::Music, Part::Requests, Part::Admin] {
            assert!(ways.allows(vps, shut).is_err(), "{shut:?}");
        }
        assert_eq!(ways.allows(ip("192.168.0.20"), Part::Party), Ok(()));
    }

    #[test]
    fn a_way_for_guests_alone_doesnt_open_signing_in() {
        let ways = WaysIn {
            ways: Some(parse_ways("home 192.168.0.0/24 all; vps 10.20.0.1 party").unwrap()),
            proxies: Vec::new(),
        };
        let vps = ip("10.20.0.1");
        // The guests' page, and a guest's routes, for guests to follow their party.
        for open in ["/", "/web/guest.js", "/api/v1/party/join", "/api/v1/party"] {
            assert_eq!(ways.allows(vps, part(open)), Ok(()), "{open}");
        }
        // Nothing to sign in to, or to learn Melete's version from.
        for shut in [
            "/web/app.js",
            "/api/v1/auth/login",
            "/api/v1/auth/web-login",
            "/api/v1/auth/quick-connect",
            "/api/v1/auth/oidc/start",
            "/api/v1/me",
            "/api/v1/events",
            "/api/v1/health",
            "/api/v1/openapi.json",
            "/api/v1/tunnel/devices",
        ] {
            assert!(ways.allows(vps, part(shut)).is_err(), "{shut}");
        }
        assert!(!Opens(Some(vec![Part::Party])).has(Part::Account));
        assert!(Opens(Some(vec![Part::Party])).has(Part::Always));
        for household in [Part::Video, Part::Music, Part::Requests, Part::Admin] {
            assert!(
                Opens(Some(vec![household])).has(Part::Account),
                "{household:?}"
            );
        }
        assert!(Opens(None).has(Part::Account), "none set: as before");
        // Home opens everything, signing in included.
        assert_eq!(ways.allows(ip("192.168.0.20"), Part::Account), Ok(()));
    }

    #[test]
    fn each_way_opens_what_its_listed_with() {
        let ways = household();
        for part in [Part::Video, Part::Music, Part::Requests, Part::Admin] {
            assert_eq!(ways.allows(ip("192.168.0.20"), part), Ok(()));
        }
        let vps = ip("10.20.0.1");
        assert_eq!(ways.allows(vps, Part::Music), Ok(()));
        assert_eq!(ways.allows(vps, Part::Requests), Ok(()));
        assert_eq!(
            ways.allows(vps, Part::Account),
            Ok(()),
            "signing in goes through a way that opens the household's music"
        );
        assert_eq!(
            ways.allows(vps, Part::Video),
            Err("this isn't open through the way you came in (vps)".into())
        );
        assert!(ways.allows(vps, Part::Admin).is_err());
        assert_eq!(
            ways.allows(ip("203.0.113.9"), Part::Always),
            Err("this address isn't one of Melete's ways in".into())
        );
        assert_eq!(
            ways.allows(ip("127.0.0.1"), Part::Admin),
            Ok(()),
            "inside the container"
        );
        assert_eq!(
            WaysIn::default().allows(ip("203.0.113.9"), Part::Admin),
            Ok(()),
            "none set: as before"
        );
    }

    #[test]
    fn a_music_only_way_says_whether_ai_is_on_and_opens_music_ai_alone() {
        let ways = household();
        let vps = ip("10.20.0.1");
        assert_eq!(ways.allows(vps, part("/api/v1/ai")), Ok(()));
        assert_eq!(ways.allows(vps, part("/api/v1/ai/music/search")), Ok(()));
        assert!(ways.allows(vps, part("/api/v1/ai/search")).is_err());
    }

    #[test]
    fn only_a_trusted_proxy_says_who_the_client_is() {
        let ways = household();
        let said = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-forwarded-for", value.parse().unwrap());
            headers
        };
        assert_eq!(
            ways.client(ip("10.20.0.1"), &said("203.0.113.9")),
            ip("203.0.113.9")
        );
        // What the client claimed itself is left of what the proxy saw.
        assert_eq!(
            ways.client(ip("10.20.0.1"), &said("1.2.3.4, 203.0.113.9")),
            ip("203.0.113.9")
        );
        assert_eq!(
            ways.client(ip("192.168.0.20"), &said("203.0.113.9")),
            ip("192.168.0.20"),
            "not a proxy"
        );
        assert_eq!(
            ways.client(ip("10.20.0.1"), &said("garbage")),
            ip("10.20.0.1")
        );
        assert_eq!(
            ways.client(ip("10.20.0.1"), &HeaderMap::new()),
            ip("10.20.0.1")
        );
    }

    #[tokio::test]
    async fn a_refused_stream_link_is_logged_without_its_secret() {
        let app = Router::new()
            .route("/api/v1/stream/{link}", get(|| async { "file" }))
            .route("/api/v1/hls/{link}/{part}", get(|| async { "part" }))
            .layer(axum::middleware::from_fn_with_state(
                std::sync::Arc::new(household()),
                guard,
            ));
        let household_link = format!("mls_{}", "a1b2".repeat(16));
        let guest_link = format!("mls_g{}", "c3d4".repeat(16));
        let log = crate::logging::testing::capture("info");
        for path in [
            format!("/api/v1/stream/{household_link}"),
            format!("/api/v1/hls/{guest_link}/main.m3u8"),
        ] {
            let mut request = HttpRequest::get(&path).body(Body::empty()).unwrap();
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::new(ip("203.0.113.9"), 50_000)));
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        }
        let written = log.written.text();
        // Still says what was refused, and where from.
        assert_eq!(
            written.matches("refused by the ways in").count(),
            2,
            "{written}"
        );
        assert!(written.contains("/api/v1/stream/"), "{written}");
        assert!(written.contains("/main.m3u8"), "{written}");
        assert!(written.contains("203.0.113.9"), "{written}");
        for secret in [&household_link, &guest_link] {
            assert!(!written.contains(&secret[4..]), "{written}");
        }
    }

    #[test]
    fn a_way_for_guests_alone_serves_their_page_alone() {
        let ways = WaysIn {
            ways: Some(parse_ways("home 192.168.0.0/24 all; vps 10.20.0.1 party").unwrap()),
            proxies: Vec::new(),
        };
        let vps = ip("10.20.0.1");
        for guests in [
            "/web/guest.js",
            "/web/guest-party.js",
            "/web/skip-buttons.js",
            "/web/app.css",
            "/web/hls-1.7.3.mjs",
            "/web/fonts/bricolage-grotesque-1.001.woff2",
        ] {
            assert_eq!(ways.allows(vps, part(guests)), Ok(()), "{guests}");
        }
        // The household's page and what only it loads: its parties, invites, music, settings.
        for household in [
            "/web/app.js",
            "/web/watch-together.js",
            "/web/party-guests.js",
            "/web/music-player.js",
            "/web/settings.js",
            "/web/listen.css",
            "/web/licences/hls.js.txt",
            "/web/vendor/jassub-2.5.21/jassub-worker.js",
            "/web/made-up.js",
        ] {
            assert_eq!(part(household), Part::Account, "{household}");
            assert!(ways.allows(vps, part(household)).is_err(), "{household}");
            assert_eq!(
                ways.allows(ip("192.168.0.20"), part(household)),
                Ok(()),
                "{household} from home"
            );
        }
        assert!(ways.guests_only(vps));
        assert!(!ways.guests_only(ip("192.168.0.20")));
        assert!(!ways.guests_only(ip("203.0.113.9")), "in no way at all");
        assert!(
            !household().guests_only(ip("10.20.0.1")),
            "music and requests"
        );
        assert!(!WaysIn::default().guests_only(vps));
    }

    #[tokio::test]
    async fn a_way_for_guests_alone_answers_anything_else_with_a_bare_404() {
        let app = Router::new()
            .route("/web/app.js", get(|| async { "the household's page" }))
            .route("/web/guest.js", get(|| async { "the guests' page" }))
            .route("/api/v1/movies", get(|| async { "movies" }))
            .route("/api/v1/party", get(|| async { "the party" }))
            .layer(axum::middleware::from_fn_with_state(
                std::sync::Arc::new(WaysIn {
                    ways: Some(parse_ways("home 192.168.0.0/24 all; vps 10.20.0.1 party").unwrap()),
                    proxies: Vec::new(),
                }),
                guard,
            ));
        let send = |path: &'static str, from: &'static str| {
            let app = app.clone();
            async move {
                let mut request = HttpRequest::get(path).body(Body::empty()).unwrap();
                request
                    .extensions_mut()
                    .insert(ConnectInfo(SocketAddr::new(from.parse().unwrap(), 50_000)));
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 16)
                    .await
                    .unwrap();
                (status, String::from_utf8(bytes.to_vec()).unwrap())
            }
        };
        for (path, body) in [
            ("/web/guest.js", "the guests' page"),
            ("/api/v1/party", "the party"),
        ] {
            assert_eq!(
                send(path, "10.20.0.1").await,
                (StatusCode::OK, body.to_owned())
            );
        }
        for path in [
            "/web/app.js",
            "/api/v1/movies",
            "/api/v1/me",
            "/somewhere/else",
        ] {
            assert_eq!(
                send(path, "10.20.0.1").await,
                (StatusCode::NOT_FOUND, String::new()),
                "{path}"
            );
        }
        // From home, everything; from no way at all, still told why, to check a setup by.
        assert_eq!(send("/web/app.js", "192.168.0.20").await.0, StatusCode::OK);
        let (status, body) = send("/web/app.js", "203.0.113.9").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("isn't one of Melete's ways in"), "{body}");
    }

    #[tokio::test]
    async fn the_guard_lets_through_what_the_way_opens() {
        let app = Router::new()
            .route("/api/v1/music/artists", get(|| async { "music" }))
            .route("/api/v1/movies", get(|| async { "movies" }))
            .route(
                "/api/v1/me",
                get(
                    |Extension(ClientAddr(client)): Extension<ClientAddr>| async move {
                        client.to_string()
                    },
                ),
            )
            .layer(axum::middleware::from_fn_with_state(
                std::sync::Arc::new(household()),
                guard,
            ));
        let send = |path: &'static str, from: &'static str, forwarded: Option<&'static str>| {
            let app = app.clone();
            async move {
                let mut request = HttpRequest::get(path).body(Body::empty()).unwrap();
                request
                    .extensions_mut()
                    .insert(ConnectInfo(SocketAddr::new(from.parse().unwrap(), 50_000)));
                if let Some(f) = forwarded {
                    request
                        .headers_mut()
                        .insert("x-forwarded-for", f.parse().unwrap());
                }
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 16)
                    .await
                    .unwrap();
                (status, String::from_utf8(bytes.to_vec()).unwrap())
            }
        };
        assert_eq!(
            send("/api/v1/music/artists", "10.20.0.1", None).await.0,
            StatusCode::OK
        );
        let (status, body) = send("/api/v1/movies", "10.20.0.1", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("the way you came in (vps)"), "{body}");
        assert_eq!(
            send("/api/v1/movies", "192.168.0.20", None).await.0,
            StatusCode::OK
        );
        assert_eq!(
            send("/api/v1/movies", "203.0.113.9", None).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send("/api/v1/me", "10.20.0.1", Some("203.0.113.9")).await,
            (StatusCode::OK, "203.0.113.9".into()),
            "the client, as the trusted proxy says"
        );
        assert_eq!(
            send("/api/v1/me", "192.168.0.20", Some("203.0.113.9"))
                .await
                .1,
            "192.168.0.20",
            "anyone else's word isn't taken"
        );
    }
}

#[cfg(test)]
mod limit_tests;
