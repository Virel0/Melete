use super::*;
use crate::ways_in::{parse_nets, parse_ways};

struct From<'a> {
    peer: &'a str,
    ways: Option<&'a str>,
    proxies: &'a str,
    headers: &'a [(&'static str, &'static str)],
}

const DIRECT: From = From {
    peer: "192.168.1.20",
    ways: None,
    proxies: "",
    headers: &[],
};

/// Whether a device coming in so is shown to the user it names, noted as the guard does.
fn shown(from: &From) -> bool {
    let ways = WaysIn {
        ways: from.ways.map(|w| parse_ways(w).unwrap()),
        proxies: parse_nets(from.proxies).unwrap(),
    };
    let peer: IpAddr = from.peer.parse().unwrap();
    let mut headers = HeaderMap::new();
    for (name, value) in from.headers {
        headers.append(*name, value.parse().unwrap());
    }
    Came {
        client: Some(ways.client(peer, &headers)),
        peer: Some(peer),
        opens: Some(ways.opens(peer)),
        ways: Some(Arc::new(ways)),
        arrival: None,
        forwarded: says_forwarded(&headers),
    }
    .is_home_for(7)
}

#[test]
fn a_private_address_is_home_and_a_public_one_isnt() {
    assert!(shown(&DIRECT));
    assert!(shown(&From {
        peer: "::ffff:192.168.1.20",
        ..DIRECT
    }));
    assert!(shown(&From {
        peer: "fd00::5",
        ..DIRECT
    }));
    assert!(!shown(&From {
        peer: "203.0.113.9",
        ..DIRECT
    }));
    assert!(!shown(&From {
        peer: "2001:db8::9",
        ..DIRECT
    }));
}

#[test]
fn a_way_in_must_open_everything() {
    let ways = Some("home 192.168.1.0/24 all; other 10.20.0.0/24 music,requests");
    assert!(shown(&From { ways, ..DIRECT }));
    assert!(!shown(&From {
        ways,
        peer: "10.20.0.5",
        ..DIRECT
    }));
    let host = Some("home 192.168.1.0/24 all; relay 10.20.0.1 all");
    assert!(
        !shown(&From {
            ways: host,
            peer: "10.20.0.1",
            ..DIRECT
        }),
        "most likely a relay"
    );
}

#[test]
fn a_proxy_is_believed_only_when_trusted() {
    let proxy = |proxies, headers| From {
        peer: "192.168.1.2",
        ways: None,
        proxies,
        headers,
    };
    let inside: &[_] = &[("x-forwarded-for", "192.168.1.20")];
    let outside: &[_] = &[("x-forwarded-for", "203.0.113.9")];
    assert!(shown(&proxy("192.168.1.2", inside)));
    assert!(!shown(&proxy("192.168.1.2", outside)));
    // Not trusted: every client would look like the proxy, so none is taken to be at home.
    assert!(!shown(&proxy("", inside)));
    assert!(!shown(&proxy("", outside)));
    assert!(!shown(&proxy("", &[("cf-connecting-ip", "203.0.113.9")])));
    assert!(
        !shown(&proxy("192.168.1.2", &[("via", "1.1 relay")])),
        "it says nobody's address"
    );
}

#[tokio::test]
async fn the_tunnel_shows_a_device_to_its_own_user_alone() {
    let through = |user| Came {
        client: None,
        peer: None,
        ways: None,
        opens: None,
        arrival: Some(Arrival::device_for_testing(user, vec![Part::Music])),
        forwarded: false,
    };
    assert!(through(7).is_home_for(7));
    assert!(!through(8).is_home_for(7));
}

#[test]
fn an_address_nobody_noted_is_not_home() {
    let came = Came {
        client: None,
        peer: None,
        ways: None,
        opens: None,
        arrival: None,
        forwarded: false,
    };
    assert!(!came.is_home_for(7));
}
