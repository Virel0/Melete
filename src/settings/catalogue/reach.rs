//! How Melete is reached from outside the house: its own WireGuard tunnel, and its own HTTPS.
//! Their ports stay in `.env`, as compose publishes them; what Melete alone reads is set here.

use super::*;

pub(super) const TUNNEL: Service = Service {
    key: "tunnel",
    name: "Melete's own tunnel (WireGuard)",
    group: Group::SignIn,
    purpose: "Guests and devices reaching Melete through WireGuard",
    about: "Melete answers WireGuard itself on the UDP port compose.tunnel.yaml publishes (MELETE_TUNNEL_PORT in .env, which only compose can publish), so watch party guests and household devices outside the house reach Melete's own pages and nothing else on the network. Set the address they reach it at here before starting it. Nothing is sent anywhere: the address goes only into the WireGuard configs Melete hands out. Melete reads these when it starts, so a change counts from its next start.",
    fields: &[
        field(
            "MELETE_TUNNEL_ENDPOINT",
            "Address from outside",
            "Where guests and devices reach the tunnel's port from outside: a host name or address, with :port when the router forwards another, e.g. melete.example or melete.example:51821. Needed once the port is set; used from Melete's next start.",
            Input::Text,
        ),
        field(
            "MELETE_TUNNEL_NET",
            "Addresses inside the tunnel",
            "A private range in CIDR form, 10.73.0.0/24 when empty: Melete has its first address, guests and devices the rest. Pick one unlikely to be a guest's own home network. Used from Melete's next start; a device whose address falls outside a new range has to be added again.",
            Input::Text,
        ),
    ],
};

pub(super) const HTTPS: Service = Service {
    key: "https",
    name: "HTTPS",
    group: Group::SignIn,
    purpose: "Melete's own HTTPS, behind a passthrough",
    about: "Melete serves HTTPS itself on the port compose.tls.yaml publishes (MELETE_TLS_PORT in .env), with the certificate files from the folder it mounts (or, with Certificates on, compose.tls-acme.yaml and the certificate Melete gets itself). Here is what Melete alone reads about it. Nothing is sent anywhere. Melete reads it when it starts, so a change counts from its next start.",
    fields: &[field(
        "MELETE_TLS_PROXY_PROTOCOL",
        "Client addresses from the passthrough",
        "On when a proxy in front (a VPS) passes HTTPS through as it is and says who each client is in a PROXY protocol header. The header is believed only from MELETE_TRUSTED_PROXIES, and a connection from one of them without it is refused, so turn it on at both ends together. Used from Melete's next start, and only while HTTPS is on; until then System status says it's ignored.",
        Input::Toggle { on: "on" },
    )],
};
