use reqwest::Url;

use super::*;
use crate::proxy::{Http, testing};

fn sent(host: &str) -> Sent {
    Sent {
        host: host.into(),
        body_bytes: Some(10),
        ..Sent::blank(false)
    }
}

const TMDB: Purpose = Purpose::Service(Service::Tmdb);

#[test]
fn requests_are_kept_for_a_day_and_hours_for_a_week() {
    let mut log = Log::default();
    let start = 1_800_000_000 / 3600 * 3600;
    let first = log.leaving(TMDB, sent("a"), start);
    log.ended(
        first,
        TMDB,
        End {
            status: Some(200),
            answer_bytes: Some(500),
            took_ms: 3,
            ..End::default()
        },
    );
    let second = log.leaving(Purpose::Indexers, sent("b"), start + 60);
    log.ended(second, Purpose::Indexers, End::default());
    let hour: Vec<_> = log.hours().collect();
    let count = |requests, failed, sent_bytes, answer_bytes| Count {
        requests,
        failed,
        refused: 0,
        sent_bytes,
        answer_bytes,
    };
    assert_eq!(
        hour,
        [
            (start, TMDB, count(1, 0, 10, 500)),
            (start, Purpose::Indexers, count(1, 1, 10, 0))
        ]
    );
    let found = log.latest(None, None, 10);
    assert_eq!(found[1].outcome, Outcome::Answered);
    assert_eq!(found[0].outcome, Outcome::Failed);
    assert_eq!(log.latest(Some("tmdb"), None, 10).len(), 1);
    assert_eq!(log.latest(None, Some(second), 10).len(), 1);

    log.forget(start + KEPT);
    assert_eq!(log.latest(None, None, 10).len(), 2, "a day old, not older");
    log.forget(start + KEPT + 1);
    assert_eq!(log.latest(None, None, 10).len(), 1);
    // One forgotten before its answer came changes nothing.
    log.ended(first, TMDB, End::default());
    assert_eq!(log.hours().count(), 2);
    log.forget(start + (HOURS - 1) * 3600);
    assert_eq!(log.hours().count(), 2);
    log.forget(start + HOURS * 3600);
    assert_eq!(log.hours().count(), 0);
}

#[test]
fn only_so_many_are_kept() {
    let mut log = Log::default();
    for n in 0..MOST + 5 {
        log.leaving(TMDB, sent(&n.to_string()), 1_800_000_000);
    }
    assert_eq!(log.sent.len(), MOST);
    assert_eq!(log.latest(None, None, 1)[0].host, (MOST + 4).to_string());
}

#[test]
fn every_purpose_has_a_key_and_a_name_of_its_own() {
    let keys: std::collections::BTreeSet<_> = Purpose::all().map(Purpose::key).collect();
    let names: std::collections::BTreeSet<_> = Purpose::all().map(Purpose::name).collect();
    assert_eq!(keys.len(), Purpose::all().count());
    assert_eq!(names.len(), Purpose::all().count());
    assert_eq!(Purpose::all().min(), Some(Purpose::FIRST));
}

/// Secrets as they come, none of which may be kept wherever they stand.
const SECRETS: &[&str] = &[
    "0123456789abcdef0123456789abcdef",
    "AbCdEfGhIjKlMnOpQrStUvWxYz",
    "a1b2c3d4e5",
    "8f14e45f-ceea-467f-9c1e-111111111111",
    "123456789012",
    "correct horse",
    "p%40ssw0rd!",
];

#[test]
fn a_key_is_left_out_wherever_it_stands() {
    let entered = [
        Purpose::Indexers,
        Purpose::TorrentFiles,
        Purpose::Webhook,
        Purpose::Jellyfin,
        Purpose::Vpn,
        Purpose::Certificates,
        Purpose::Service(Service::Arr),
        Purpose::Service(Service::Oidc),
        Purpose::Service(Service::StyledSubtitles),
        Purpose::Service(Service::OpenSubtitles),
        Purpose::Service(Service::Slskd),
    ];
    for (which, secret) in SECRETS.iter().enumerate() {
        for purpose in entered {
            for path in [format!("/{secret}"), format!("/api/{secret}/feed.xml")] {
                let kept = blank::path(purpose, &path);
                assert!(!kept.contains(secret), "{purpose:?} keeps secret {which}");
            }
        }
        for name in [
            "apikey", "api_key", "passkey", "token", "r", "auth", "key", "X",
        ] {
            let mut url = Url::parse("http://user:secret@indexer.example/api").unwrap();
            url.query_pairs_mut().append_pair(name, secret);
            let kept = blank::query(Purpose::Indexers, &url);
            assert_eq!(kept[0].value, None, "{name}");
            let said = if name == "X" { "…" } else { name };
            assert_eq!(
                kept[0].name, said,
                "only a name known to go with a key is said"
            );
        }
        // A key where the name goes, with and without a value.
        for query in [secret.to_string(), format!("{secret}=1")] {
            let mut url = Url::parse("http://indexer.example/api").unwrap();
            url.set_query(Some(&query));
            for purpose in Purpose::all() {
                let kept = blank::query(purpose, &url);
                assert_eq!((kept[0].name.as_str(), &kept[0].value), ("…", &None));
            }
        }
        // Under a harmless name, in an address that can be a key as a whole.
        let mut url = Url::parse("http://hooks.example/").unwrap();
        url.query_pairs_mut().append_pair("t", secret);
        for purpose in [Purpose::Webhook, Purpose::TorrentFiles] {
            assert_eq!(blank::query(purpose, &url)[0].value, None);
        }
        let mut headers = reqwest::header::HeaderMap::new();
        for name in ["authorization", "x-api-key", "cookie", "api-key", "title"] {
            headers.insert(name, secret.parse().unwrap());
        }
        assert!(blank::headers(&headers).iter().all(|h| h.value.is_none()));
        let body =
            serde_json::json!({ "q": "words", "api_key": secret, "in": [{ "Password": secret }] });
        for purpose in Purpose::all() {
            let kept = blank::body(purpose, body.to_string().as_bytes()).unwrap_or_default();
            assert!(!kept.contains(secret), "{purpose:?} keeps {kept}");
        }
    }
}

#[test]
fn what_is_harmless_can_be_read() {
    let url = "http://i.example/api?t=tvsearch&q=a+show&season=2&apikey=x";
    let kept = blank::query(Purpose::Indexers, &Url::parse(url).unwrap());
    let values: Vec<_> = kept.iter().map(|n| n.value.as_deref()).collect();
    assert_eq!(values, [Some("tvsearch"), Some("a show"), Some("2"), None]);
    let arr = Purpose::Service(Service::Arr);
    assert_eq!(blank::path(arr, "/api/v3/series"), "/api/v3/series");
    assert_eq!(blank::path(TMDB, "/3/movie/603"), "/3/movie/603");
    assert_eq!(blank::path(Purpose::Webhook, "/alerts"), "/…");
    assert_eq!(blank::path(Purpose::Webhook, "/"), "/");
    let lines = Purpose::Service(Service::Translation);
    assert_eq!(
        blank::body(lines, br#"{"a":1}"#).as_deref(),
        Some(r#"{"a":1}"#)
    );
    let long = serde_json::json!("é".repeat(9_000)).to_string();
    assert_eq!(
        blank::body(lines, long.as_bytes()).unwrap().chars().count(),
        4_001
    );
    // Logins go in the first three's bodies, and what someone watched or listened to in the
    // others'.
    for service in [
        Service::Deluge,
        Service::OpenSubtitles,
        Service::Oidc,
        Service::OpenRouter,
        Service::ListenBrainz,
    ] {
        assert_eq!(blank::body(Purpose::Service(service), b"{}"), None);
    }
}

/// The number of the latest noted so far: a port is used again by one test after another, so a
/// test counts only what comes after.
fn so_far() -> u64 {
    log().next
}

/// What was noted of requests to `port` after `since`.
fn to(port: u16, since: u64) -> Vec<Sent> {
    let mut all = log().latest(None, None, MOST);
    all.retain(|sent| sent.port == Some(port) && sent.id > since);
    all
}

#[tokio::test]
async fn a_request_is_noted_as_it_leaves_with_how_it_ended() {
    let (site, _) = testing::site("hello").await;
    let since = so_far();
    let http = Http::new(Service::Deluge, |b| b).unwrap();
    let request = http
        .post(format!("http://{site}/json?token=hunter2"))
        .basic_auth("me", Some("hunter2"))
        .json(&serde_json::json!({ "params": ["hunter2"] }));
    assert_eq!(request.send().await.unwrap().text().await.unwrap(), "hello");
    let noted = to(site.port(), since);
    assert_eq!(noted.len(), 1);
    let text = serde_json::to_string(&noted).unwrap();
    assert!(
        !text.contains("hunter2") && !text.contains("aHVudGVy"),
        "{text}"
    );
    assert_eq!(
        (noted[0].purpose, noted[0].path.as_str()),
        ("deluge", "/json")
    );
    assert_eq!(noted[0].body_bytes, Some(22));
    assert_eq!(noted[0].status, Some(200));
    assert!(noted[0].took_ms.is_some() && !noted[0].proxied);

    // Nobody there, and one given up on.
    let nowhere = testing::nothing_at().await;
    let gone = http.get(format!("http://{nowhere}/")).send().await;
    assert!(gone.is_err());
    assert_eq!(to(nowhere.port(), since)[0].outcome, Outcome::Failed);
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = silent.local_addr().unwrap();
    let asking = http.get(format!("http://{silent}/")).send();
    let _ = tokio::time::timeout(std::time::Duration::from_millis(20), asking).await;
    assert_eq!(to(silent.port(), since)[0].outcome, Outcome::Failed);
}

#[tokio::test]
async fn a_plain_connection_is_noted_too() {
    let (site, _) = testing::site("hello").await;
    let since = so_far();
    let made = crate::proxy::stream::connect(Service::Seedbox, "127.0.0.1", site.port()).await;
    assert!(made.is_ok());
    let noted = to(site.port(), since);
    assert_eq!(
        (noted[0].method.as_str(), noted[0].purpose),
        ("SFTP", "seedbox")
    );
    assert_eq!(
        (noted[0].outcome, noted[0].status),
        (Outcome::Answered, None)
    );
}

#[tokio::test]
async fn where_redirects_lead_is_noted_and_a_webhooks_host_never_is() {
    let since = so_far();
    let nowhere = testing::nothing_at().await;
    let app = axum::Router::new().route(
        "/",
        axum::routing::get(move || async move {
            axum::response::Redirect::temporary(&format!("http://localhost:{}/x", nowhere.port()))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for (purpose, host, led_to) in [
        (Purpose::Indexers, "127.0.0.1", "localhost"),
        (Purpose::Webhook, "…", "…"),
    ] {
        let http = Http::through(purpose, false, |b| b).unwrap();
        assert!(http.get(format!("http://{site}/")).send().await.is_err());
        let noted = &to(site.port(), since)[0];
        assert_eq!(
            (noted.host.as_str(), noted.outcome),
            (host, Outcome::Failed)
        );
        assert_eq!(noted.redirected_to, [led_to]);
    }
    // One a service won't be sent on to is neither asked nor noted.
    let http = Http::new(Service::CoverArt, |b| {
        b.redirect(crate::proxy::redirects(4, "elsewhere", |_| false))
    });
    let refused = http.unwrap().get(format!("http://{site}/")).send().await;
    assert!(refused.is_err());
    assert!(to(site.port(), since)[0].redirected_to.is_empty());
}
