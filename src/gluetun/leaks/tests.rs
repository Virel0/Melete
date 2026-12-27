use super::*;
use crate::proxy::testing as proxied;
use crate::proxy::{Kind, Setup};

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn server(at: &str, organization: &str) -> Server {
    Server {
        ip: ip(at),
        organization: organization.into(),
        country: "Sweden".into(),
    }
}

const HOME4: &str = "198.51.100.20";
const HOME6: &str = "2001:db8:1:2::20";

fn answers(ipv4: Option<&str>, ipv6: Option<&str>, resolver: &str) -> Answers {
    Answers {
        own: vec![ip(HOME4), ip(HOME6)],
        ipv4: ipv4.map(ip),
        ipv6: ipv6.map(ip),
        servers: vec![server(resolver, "Quiet DNS"), server(resolver, "Quiet DNS")],
    }
}

#[test]
fn a_tunnel_that_comes_out_elsewhere_hides_the_household() {
    let shown = Some(ip("203.0.113.7"));
    let found = judge(answers(Some("203.0.113.7"), None, "203.0.113.53"), shown);
    assert_eq!(found.verdict, Verdict::Hidden);
    assert_eq!(found.ipv4, shown);
    assert!(found.message.contains("comes out at 203.0.113.7, not at"));
    assert!(found.message.contains("Nothing gets out over IPv6"));
    assert!(!found.message.contains("may not be Gluetun's"));
    assert_eq!(found.resolvers.len(), 1, "each named once");
    // A proxy that isn't the VPN's is said to be.
    let other = judge(answers(Some("192.0.2.9"), None, "192.0.2.53"), shown);
    assert!(other.message.contains("may not be Gluetun's"), "{other:?}");
}

/// The household's own address shows in no answer, whichever way it leaks.
#[test]
fn any_way_home_is_a_leak_and_the_address_isnt_repeated() {
    let elsewhere = Some("203.0.113.7");
    for leak in [
        answers(Some(HOME4), None, "203.0.113.53"),
        // Another device's address in the same household network.
        answers(elsewhere, Some("2001:db8:1:2::99"), "203.0.113.53"),
        answers(elsewhere, None, HOME4),
        answers(elsewhere, None, "2001:db8:1:2::1"),
    ] {
        let found = judge(leak, Some(ip(HOME4)));
        assert_eq!(found.verdict, Verdict::Exposed, "{found:?}");
        let said = serde_json::to_string(&found).unwrap();
        assert!(
            !said.contains(HOME4) && !said.contains("2001:db8:1:2"),
            "{said}"
        );
    }
}

#[test]
fn too_little_to_compare_is_never_called_hidden() {
    let nothing = judge(answers(None, None, "203.0.113.53"), None);
    assert_eq!(nothing.verdict, Verdict::Unsure);
    let mut unknown = answers(Some("203.0.113.7"), None, "203.0.113.53");
    unknown.own.clear();
    unknown.servers.clear();
    let found = judge(unknown, None);
    assert_eq!(found.verdict, Verdict::Unsure);
    assert!(found.message.contains("couldn't be found out"), "{found:?}");
}

/// Directly and through the proxy, against stand-ins: only the three addresses are asked, and
/// a proxy that's gone sends nothing direct.
#[tokio::test]
async fn it_asks_once_each_way() {
    let (site, direct) = proxied::site(HOME4).await;
    let (proxy, through) = proxied::http_proxy("203.0.113.7").await;
    let asked = Asked {
        ipv4: format!("http://{site}/v4"),
        ipv6: format!("http://{site}/v6"),
        dns: format!("http://{site}/dns"),
    };
    let setup = |at| Setup {
        at: Some(proxied::proxy(Kind::Http, at)),
        through: Vec::new(),
    };
    let (found, _) = proxied::with(setup(proxy), check(&asked, None)).await;
    let found = found.unwrap();
    assert_eq!(found.verdict, Verdict::Hidden, "{found:?}");
    assert_eq!(found.ipv4, Some(ip("203.0.113.7")));
    assert_eq!(direct.lock().unwrap().requests.len(), 2);
    assert_eq!(through.lock().unwrap().requests.len(), 3);

    let gone = proxied::nothing_at().await;
    let (found, _) = proxied::with(setup(gone), check(&asked, None)).await;
    assert_eq!(found.unwrap().verdict, Verdict::Unsure);
    assert_eq!(
        direct.lock().unwrap().requests.len(),
        4,
        "only the direct two"
    );
}

#[test]
fn each_dns_check_has_a_name_of_its_own() {
    let (one, two) = (Asked::fresh().unwrap(), Asked::fresh().unwrap());
    assert_ne!(one.dns, two.dns);
    assert!(one.dns.starts_with("https://") && one.ipv6.starts_with("https://"));
}
