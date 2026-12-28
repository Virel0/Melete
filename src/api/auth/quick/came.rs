//! Whether a device asking to be signed in is at home, as far as Melete can be sure.

use std::convert::Infallible;
use std::net::IpAddr;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

use super::*;
use crate::tunnel::Arrival;
use crate::ways_in::WaysIn;

/// How a request came in, as [`crate::ways_in::guard`] and the tunnel noted it.
pub(in super::super) struct Came {
    client: Option<IpAddr>,
    peer: Option<IpAddr>,
    ways: Option<Arc<WaysIn>>,
    opens: Option<Opens>,
    arrival: Option<Arrival>,
    forwarded: bool,
}

impl<S: Sync> FromRequestParts<S> for Came {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        let noted = &parts.extensions;
        Ok(Came {
            client: noted.get().map(|ClientAddr(ip)| *ip),
            peer: noted
                .get()
                .map(|ConnectInfo(a): &ConnectInfo<SocketAddr>| a.ip()),
            ways: noted.get().cloned(),
            opens: noted.get().cloned(),
            arrival: noted.get().cloned(),
            forwarded: says_forwarded(&parts.headers),
        })
    }
}

/// Whether a proxy says it passed the request on.
fn says_forwarded(headers: &HeaderMap) -> bool {
    headers.keys().any(|name| {
        let name = name.as_str();
        matches!(name, "forwarded" | "via" | "x-real-ip" | "cf-connecting-ip")
            || name.starts_with("x-forwarded-")
            || name.starts_with("tailscale-")
    })
}

impl Came {
    /// Whether the device may be shown to user `user_id` to approve in one step: it asked from
    /// a private address, by a way in that opens everything, and no proxy Melete doesn't trust
    /// stands in between, whose clients would all look at home; or it came through that user's
    /// own device on Melete's tunnel.
    pub(super) fn is_home_for(&self, user_id: i64) -> bool {
        if let Some(arrival) = &self.arrival {
            return arrival.signs_in(user_id);
        }
        let (Some(client), Some(peer), Some(ways)) = (self.client, self.peer, &self.ways) else {
            return false;
        };
        let (client, peer) = (client.to_canonical(), peer.to_canonical());
        // The connection's own address, though a proxy passed it on: nobody trusted said whose.
        if client == peer && self.forwarded {
            return false;
        }
        // One host as a way in is most likely a proxy or a tunnel that isn't set as trusted.
        if ways
            .untrusted_single_hosts()
            .iter()
            .any(|(_, host)| *host == peer)
        {
            return false;
        }
        crate::proxy::addresses::local(client)
            && self.opens.as_ref().is_none_or(|o| o.has(Part::Admin))
    }
}

#[cfg(test)]
mod tests;
