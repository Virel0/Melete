use std::collections::BTreeSet;

use super::known::built_in;
use super::testing::{allowing, alone, times};
use super::*;
use crate::outgoing::{self, Outcome};
use crate::proxy::{self, Http, Kind, Service, Setup, said};

const LYRICS: Purpose = Purpose::Service(Service::Lyrics);
const TMDB: Purpose = Purpose::Service(Service::Tmdb);
const SFTP: Purpose = Purpose::Service(Service::Seedbox);

fn rules(allowed: &[(Purpose, &str)]) -> Rules {
    Rules {
        on: true,
        allowed: allowed.iter().map(|(p, h)| (*p, kept(*p, h))).collect(),
    }
}

/// What the log says of the latest request to `port`.
fn latest(port: u16) -> outgoing::Sent {
    let all = outgoing::log().latest(None, None, usize::MAX);
    all.into_iter().find(|s| s.port == Some(port)).unwrap()
}

#[test]
fn an_address_is_allowed_for_one_purpose_alone() {
    let rules = rules(&[
        (LYRICS, "lrclib.net"),
        (TMDB, "*.example.org"),
        (SFTP, "2001:DB8::1"),
        (Purpose::Webhook, "alerts.example"),
    ]);
    assert!(rules.allows(LYRICS, "lrclib.net"));
    assert!(rules.allows(LYRICS, "LRCLIB.net"));
    for other in [
        "www.lrclib.net",
        "lrclib.net.example.org",
        "xlrclib.net",
        "",
    ] {
        assert!(!rules.allows(LYRICS, other), "{other}");
    }
    assert!(!rules.allows(TMDB, "lrclib.net"), "another purpose's");
    assert!(rules.allows(TMDB, "a.example.org") && rules.allows(TMDB, "a.b.example.org"));
    for other in [
        "example.org",
        ".example.org",
        "badexample.org",
        "a.example.org.net",
    ] {
        assert!(!rules.allows(TMDB, other), "{other}");
    }
    assert!(rules.allows(SFTP, "[2001:db8:0:0::1]") && rules.allows(SFTP, "2001:db8::1"));
    assert!(rules.allows(Purpose::Webhook, "alerts.example"));
    assert!(!rules.allows(Purpose::Webhook, "other.example"));
    let kept: Vec<_> = rules
        .allowed()
        .filter(|(p, _)| *p == Purpose::Webhook)
        .collect();
    assert!(kept[0].1.starts_with("sha256:") && !kept[0].1.contains("alerts"));
}

#[test]
fn only_a_host_alone_is_taken() {
    for (given, taken) in [
        ("API.Example.org", "api.example.org"),
        ("192.168.1.10", "192.168.1.10"),
        ("slskd", "slskd"),
        ("my_server.lan", "my_server.lan"),
        ("[::1]", "::1"),
        ("2001:DB8::1", "2001:db8::1"),
        ("*.Example.org", "*.example.org"),
        ("bücher.example", "xn--bcher-kva.example"),
    ] {
        assert_eq!(host(given).as_deref(), Some(taken), "{given}");
    }
    for wrong in [
        "",
        " ",
        "*",
        "*.org",
        "*.",
        "*.*.example.org",
        "a.*.org",
        "*.192.168.1.10",
        "http://example.org",
        "example.org/path",
        "example.org:80",
        "user@example.org",
        "exa mple.org",
        "example.org\n",
        "example.org?x",
    ] {
        assert_eq!(host(wrong), None, "{wrong:?}");
    }
    assert_eq!(host(&"a".repeat(254)), None);
}

#[tokio::test]
async fn a_request_goes_only_where_its_allowed() {
    let (site, seen) = proxy::testing::site("hello").await;
    let asked = || seen.lock().unwrap().requests.len();
    let get = |service| {
        let http = Http::new(service, |b| b).unwrap();
        async move { http.get(format!("http://{site}/api/get")).send().await }
    };
    // Off, everything goes.
    alone(async { get(Service::Lyrics).await.unwrap() }).await;
    assert_eq!(asked(), 1);
    allowing(&[(LYRICS, "127.0.0.1")], async {
        get(Service::Lyrics).await.unwrap();
        assert_eq!(asked(), 2);
        let before = times(TMDB, "127.0.0.1");
        let refused = get(Service::Tmdb).await.unwrap_err();
        assert_eq!(said(refused), Unreachable::NotAllowed.to_string());
        assert_eq!(asked(), 2, "nothing reached it");
        assert!(times(TMDB, "127.0.0.1") > before);
        let noted = latest(site.port());
        assert_eq!(noted.outcome, Outcome::Refused);
        assert_eq!(noted.purpose, "tmdb");
    })
    .await;
}

#[tokio::test]
async fn a_refused_name_isnt_looked_up() {
    // A resolver that fails the test's request differently from the firewall.
    struct Asked(Arc<Mutex<Vec<String>>>);
    impl reqwest::dns::Resolve for Asked {
        fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
            self.0.lock().unwrap().push(name.as_str().to_owned());
            Box::pin(async { Err("no such name".into()) })
        }
    }
    let names = Arc::new(Mutex::new(Vec::new()));
    let given = names.clone();
    let http = Http::new(Service::Lyrics, move |b| {
        b.dns_resolver(Arc::new(Asked(given.clone())))
    })
    .unwrap();
    allowing(&[(LYRICS, "allowed.example")], async {
        for (name, asked) in [("refused.example", 0), ("allowed.example", 1)] {
            let failed = http.get(format!("https://{name}/")).send().await;
            assert!(failed.is_err());
            assert_eq!(names.lock().unwrap().len(), asked, "{name}");
        }
    })
    .await;
}

/// A site at 127.0.0.1 that sends every request on to `to`.
async fn sends_on(to: String) -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.read(&mut [0; 4096]).await;
            let answer = format!(
                "HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    at
}

#[tokio::test]
async fn a_redirect_leads_only_where_its_allowed() {
    let (site, seen) = proxy::testing::site("hello").await;
    let first = sends_on(format!("http://localhost:{}/there", site.port())).await;
    let http = Http::new(Service::Lyrics, |b| b).unwrap();
    let ask = || async { http.get(format!("http://{first}/")).send().await };
    allowing(&[(LYRICS, "127.0.0.1"), (TMDB, "localhost")], async {
        let refused = ask().await.unwrap_err();
        assert_eq!(said(refused), Unreachable::NotAllowed.to_string());
        assert!(times(LYRICS, "localhost") > 0);
        let noted = latest(first.port());
        assert_eq!(noted.outcome, Outcome::Refused);
        assert_eq!(noted.redirected_to, ["localhost"]);
    })
    .await;
    assert!(seen.lock().unwrap().requests.is_empty());
    allowing(&[(LYRICS, "127.0.0.1"), (LYRICS, "localhost")], async {
        assert!(ask().await.unwrap().status().is_success());
    })
    .await;
    assert_eq!(seen.lock().unwrap().requests.len(), 1);
}

#[tokio::test]
async fn whats_sent_through_a_proxy_needs_the_proxy_allowed_too() {
    let (at, seen) = proxy::testing::http_proxy("hello").await;
    let setup = Setup {
        at: Some(proxy::testing::proxy(Kind::Http, at)),
        through: vec![Service::Lyrics],
    };
    proxy::testing::with(setup, async {
        let http = Http::new(Service::Lyrics, |b| b).unwrap();
        let ask = || async { http.get("http://lrclib.net/api/get").send().await };
        allowing(&[(LYRICS, "lrclib.net")], async {
            assert!(ask().await.is_err());
            assert!(times(Purpose::Proxy, "127.0.0.1") > 0);
        })
        .await;
        allowing(&[(Purpose::Proxy, "127.0.0.1")], async {
            assert!(ask().await.is_err());
        })
        .await;
        assert!(seen.lock().unwrap().requests.is_empty());
        let both = [(LYRICS, "lrclib.net"), (Purpose::Proxy, "127.0.0.1")];
        allowing(&both, async { ask().await.unwrap() }).await;
        assert_eq!(seen.lock().unwrap().requests.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn connections_that_arent_http_are_held_to_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    allowing(&[(TMDB, "127.0.0.1")], async {
        let sftp = proxy::stream::connect(Service::Seedbox, "127.0.0.1", port).await;
        let refused = sftp.err().unwrap();
        assert_eq!(refused.to_string(), Unreachable::NotAllowed.to_string());
        let noted = latest(port);
        assert_eq!(
            (noted.method.as_str(), noted.outcome),
            ("SFTP", Outcome::Refused)
        );

        let servers = [format!("127.0.0.1:{port}")];
        let values = ["value".to_owned()];
        let dns = crate::desec::wait_served(&servers, "_acme-challenge.example.org", &values, None);
        let refused = dns.await.unwrap_err();
        assert_eq!(refused.to_string(), Unreachable::NotAllowed.to_string());
    })
    .await;
    let waiting = std::time::Duration::from_millis(50);
    assert!(
        tokio::time::timeout(waiting, listener.accept())
            .await
            .is_err()
    );
    allowing(&[(SFTP, "127.0.0.1")], async {
        proxy::stream::connect(Service::Seedbox, "127.0.0.1", port)
            .await
            .map(|_| ())
            .unwrap();
    })
    .await;
}

#[tokio::test]
async fn a_change_is_saved_and_used_at_once() {
    let pool = crate::db::open_in_memory().await;
    alone(async {
        load(&pool).await.unwrap();
        assert!(!super::rules().on);
        let first = Change {
            on: Some(true),
            allow: vec![
                (LYRICS, "lrclib.net".into()),
                (Purpose::Webhook, "alerts.example".into()),
            ],
            ..Change::default()
        };
        change(&pool, first).await.unwrap();
        assert_eq!(check(LYRICS, "lrclib.net"), Ok(()));
        assert_eq!(check(Purpose::Webhook, "alerts.example"), Ok(()));
        assert_eq!(
            check(LYRICS, "change.example"),
            Err(Unreachable::NotAllowed)
        );
        assert_eq!(times(LYRICS, "change.example"), 1);

        // Allowed now, it's no longer listed as refused; the rest stays as it was.
        let second = Change {
            allow: vec![(LYRICS, "change.example".into())],
            forbid: vec![
                (LYRICS, "lrclib.net".into()),
                (Purpose::Webhook, WEBHOOK.into()),
            ],
            ..Change::default()
        };
        change(&pool, second).await.unwrap();
        assert_eq!(times(LYRICS, "change.example"), 0);
        assert_eq!(check(LYRICS, "change.example"), Ok(()));
        assert!(check(LYRICS, "lrclib.net").is_err());
        assert!(check(Purpose::Webhook, "alerts.example").is_err());
    })
    .await;
    // As a restart finds it.
    alone(async {
        load(&pool).await.unwrap();
        assert_eq!(*super::rules(), rules(&[(LYRICS, "change.example")]));
    })
    .await;
    let plain: Vec<String> = sqlx::query_scalar("SELECT host FROM firewall_allowed")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(plain, ["change.example"]);
}

#[tokio::test]
async fn rules_that_cant_be_read_stop_the_start() {
    let pool = crate::db::open_in_memory().await;
    sqlx::query("DELETE FROM firewall")
        .execute(&pool)
        .await
        .unwrap();
    assert!(alone(load(&pool)).await.is_err());
    // Turned off from the container, it starts again.
    let off = Change {
        on: Some(false),
        ..Change::default()
    };
    alone(change(&pool, off)).await.unwrap();
    alone(load(&pool)).await.unwrap();
}

/// The addresses in the first column of the table in `docs/OUTSIDE-ADDRESSES.md`, which
/// `tests/outside_addresses.rs` holds to the rest of the code.
#[test]
fn every_address_the_code_knows_can_be_allowed() {
    let page = include_str!("../../docs/OUTSIDE-ADDRESSES.md");
    let listed: BTreeSet<&str> = page
        .lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter_map(|l| l.split(" | ").next())
        .flat_map(|first| first.split('`').step_by(2))
        .collect();
    let known: BTreeSet<&str> = Purpose::all()
        .flat_map(|purpose| built_in(purpose).iter().copied())
        .collect();
    assert_eq!(known, listed);
}

#[tokio::test]
async fn whats_known_follows_the_settings() {
    let pool = crate::db::open_in_memory().await;
    let known = known::hosts(&pool).await.unwrap();
    assert!(known.values().all(|used| !used), "nothing is set up");
    for (name, value) in [
        ("MELETE_MUSICBRAINZ", "on"),
        ("MELETE_SLSKD_URL", "http://slskd:5030"),
        ("MELETE_SLSKD_API_KEY", "k"),
        ("MELETE_ALERT_WEBHOOK_URL", "https://alerts.example/melete"),
        ("MELETE_PROXY_HOST", "192.168.1.10"),
        ("MELETE_PROXY_PORT", "1080"),
    ] {
        sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
            .bind(name)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }
    let known = known::hosts(&pool).await.unwrap();
    let used: Vec<(&str, &str)> = known
        .iter()
        .filter(|(_, used)| **used)
        .map(|((purpose, host), _)| (purpose.key(), host.as_str()))
        .collect();
    for wanted in [
        ("musicbrainz", "musicbrainz.org"),
        ("coverart", "*.archive.org"),
        ("slskd", "slskd"),
        ("webhook", WEBHOOK),
        ("proxy", "192.168.1.10"),
    ] {
        assert!(used.contains(&wanted), "{wanted:?} in {used:?}");
    }
    assert!(!used.iter().any(|(purpose, _)| *purpose == "tmdb"));
    assert_eq!(
        known::webhook(&pool).await.unwrap().as_deref(),
        Some("alerts.example")
    );
}
