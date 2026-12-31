use std::collections::HashMap;

use serde_json::json;

use super::testing::{Setup, start, xz};
use super::*;

#[test]
fn the_address_must_be_https_without_a_login() {
    assert!(address("https://feed.example.org/json").is_ok());
    assert!(address(" https://feed.example.org/json ").is_ok());
    for wrong in [
        "http://feed.example.org/json",
        "ftp://feed.example.org/json",
        "feed.example.org/json",
        "https://user:secret@feed.example.org/json",
        "https://feed.example.org/json#top",
        "",
    ] {
        assert!(address(wrong).is_err(), "{wrong}");
    }
    assert!(Feed::new("http://feed.example.org/json").is_err());
}

#[tokio::test]
async fn reads_searches_leniently_and_keeps_only_finished_releases() {
    let fake = start(Setup {
        searches: vec![(
            "Frieren 02".into(),
            json!([
                {"id": 1, "title": "[Group] Frieren - 02 (1080p)", "status": "complete", "extra": [1]},
                {"id": 2, "title": "[Group] Frieren - 02 (720p)", "status": "processing"},
                {"id": "3", "title": "an id that isn't a number", "status": "complete"},
                {"id": 4, "status": "complete"},
                {"title": "no id", "status": "complete"},
                {"id": 5, "title": "no status"},
                "not even an object",
                {"id": 6, "title": "[Other] Frieren - 02", "status": "complete"}
            ]),
        )],
        ..Setup::default()
    })
    .await;
    let feed = fake.feed();
    let found = feed.search("Frieren 02").await.unwrap();
    assert_eq!(
        found,
        [
            Release {
                id: 1,
                title: "[Group] Frieren - 02 (1080p)".into()
            },
            Release {
                id: 6,
                title: "[Other] Frieren - 02".into()
            },
        ]
    );
    assert!(feed.search("Nothing 01").await.unwrap().is_empty());
    assert_eq!(fake.asked(), ["search Frieren 02", "search Nothing 01"]);
}

#[tokio::test]
async fn an_answer_that_isnt_a_list_fails() {
    let fake = start(Setup {
        searches: vec![("Odd".into(), json!({"error": "busy"}))],
        ..Setup::default()
    })
    .await;
    assert!(fake.feed().search("Odd 01").await.is_err());
    assert!(fake.feed().files(9).await.is_err(), "no such release");
}

#[tokio::test]
async fn reads_a_releases_tracks_and_fonts_skipping_what_doesnt_read() {
    // Another host the answer names, only read here.
    let other = "http://cdn.example.org:9/elsewhere/sub.xz";
    let answer = json!({"files": [
        {"filename": "[Group] Frieren - 02 (1080p).mkv", "attachments": [
            {"id": 10, "type": "subtitle", "url": "attach/10.xz", "info": {"lang": "eng", "codec": "ASS", "name": "Full"}},
            {"id": 11, "type": "subtitle", "url": other, "info": {"lang": "fre"}},
            {"id": 12, "type": "subtitle", "url": "attach/12.xz", "info": {"lang": "eng", "forced": 1, "name": "Signs"}},
            {"id": 13, "type": "subtitle", "url": "attach/13.xz", "info": {"lang": "eng", "codec": "SRT"}},
            {"id": 14, "type": "subtitle", "url": "attach/14.xz", "info": {}},
            {"id": 15, "type": "subtitle", "info": {"lang": "eng"}},
            {"id": 16, "type": "subtitle", "url": "https://cdn.example.org/16.xz", "info": {"lang": "eng"}},
            {"id": 17, "type": "subtitle", "url": "//cdn.example.org/17.xz", "info": {"lang": "eng"}},
            {"id": 20, "type": "attachment", "url": "attach/20.xz", "info": {"name": "Some Sans.TTF"}},
            {"id": 21, "type": "attachment", "url": "attach/21.xz", "info": {"name": "cover.jpg"}},
            {"id": 22, "url": "attach/22.xz", "info": {"name": "nameless type.otf"}},
            // Never an address, this machine, or the feed's host on another port.
            {"id": 30, "type": "subtitle", "url": "http://192.168.1.10/30.xz", "info": {"lang": "eng"}},
            {"id": 31, "type": "subtitle", "url": "http://localhost/31.xz", "info": {"lang": "eng"}},
            {"id": 32, "type": "subtitle", "url": "http://subs.localhost./32.xz", "info": {"lang": "eng"}},
            {"id": 33, "type": "subtitle", "url": "http://[::1]/33.xz", "info": {"lang": "eng"}},
            {"id": 34, "type": "subtitle", "url": "http://100.64.0.1/34.xz", "info": {"lang": "eng"}},
            {"id": 35, "type": "subtitle", "url": "http://0x7f.1/35.xz", "info": {"lang": "eng"}},
            {"id": 36, "type": "subtitle", "url": "http://127.0.0.1:1/36.xz", "info": {"lang": "eng"}},
            {"id": 37, "type": "attachment", "url": "http://10.0.0.1/37.xz", "info": {"name": "Inner.ttf"}}
        ]},
        {"filename": "[Group] Frieren - 02 (1080p) NCOP.mkv"},
        {"attachments": []}
    ]});
    let fake = start(Setup {
        releases: HashMap::from([(1, answer)]),
        ..Setup::default()
    })
    .await;
    let files = fake.feed().files(1).await.unwrap();
    assert_eq!(files.files.len(), 2);
    let first = &files.files[0];
    let base = &fake.base;
    assert_eq!(
        first.tracks,
        [
            Track {
                url: Url::parse(&format!("{base}/attach/10.xz")).unwrap(),
                language: "eng".into(),
                name: Some("Full".into()),
            },
            Track {
                url: Url::parse(other).unwrap(),
                language: "fre".into(),
                name: None,
            },
        ]
    );
    assert_eq!(
        first.fonts,
        [FontFile {
            url: Url::parse(&format!("{base}/attach/20.xz")).unwrap(),
            name: "Some Sans.TTF".into(),
        }]
    );
    assert_eq!(
        files.hosts,
        HashSet::from([base.clone(), "http://cdn.example.org:9".to_owned()])
    );
    assert!(files.files[1].tracks.is_empty());
}

#[tokio::test]
async fn downloads_only_from_the_answers_hosts_unpacking_xz_within_the_cap() {
    let script = b"[Script Info]\nScriptType: v4.00+\n".to_vec();
    let fake = start(Setup {
        files: HashMap::from([
            ("/attach/1.xz".to_owned(), xz(&script)),
            ("/attach/plain".to_owned(), script.clone()),
            (
                "/attach/bomb.xz".to_owned(),
                xz(&vec![b'a'; 3 * 1024 * 1024]),
            ),
            ("/attach/big".to_owned(), vec![b'a'; 2 * 1024 * 1024]),
            ("/moved/here".to_owned(), b"redirect:/attach/plain".to_vec()),
            (
                "/moved/away".to_owned(),
                b"redirect:http://elsewhere.example/x".to_vec(),
            ),
            (
                "/moved/https".to_owned(),
                b"redirect:https://127.0.0.1/attach/plain".to_vec(),
            ),
        ]),
        ..Setup::default()
    })
    .await;
    let feed = fake.feed();
    let hosts = HashSet::from([fake.base.clone()]);
    let at = |path: &str| Url::parse(&format!("{}{path}", fake.base)).unwrap();
    let mb = 1024 * 1024;
    assert_eq!(
        feed.download(&at("/attach/1.xz"), &hosts, mb)
            .await
            .unwrap(),
        script
    );
    assert_eq!(
        feed.download(&at("/attach/plain"), &hosts, mb)
            .await
            .unwrap(),
        script
    );
    assert_eq!(
        feed.download(&at("/moved/here"), &hosts, mb).await.unwrap(),
        script
    );
    let too_large = |r: anyhow::Result<Vec<u8>>| r.unwrap_err().is::<TooLarge>();
    assert!(too_large(
        feed.download(&at("/attach/bomb.xz"), &hosts, mb).await
    ));
    assert!(too_large(
        feed.download(&at("/attach/big"), &hosts, mb).await
    ));
    assert!(feed.download(&at("/moved/away"), &hosts, mb).await.is_err());
    assert!(
        feed.download(&at("/moved/https"), &hosts, mb)
            .await
            .is_err()
    );
    let before = fake.asked().len();
    // A host not named in the answer is never asked.
    let elsewhere = Url::parse("http://localhost:1/attach/plain").unwrap();
    assert!(feed.download(&elsewhere, &hosts, mb).await.is_err());
    assert_eq!(fake.asked().len(), before);
}

#[test]
fn private_and_local_addresses_are_off_limits() {
    for ip in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.10",
        "169.254.1.1",
        "100.64.0.1",
        "100.127.255.255",
        "0.0.0.0",
        "::",
        "::1",
        "fc00::1",
        "fe80::1",
        "::ffff:192.168.1.10",
        "::ffff:100.64.0.1",
        "::ffff:0.0.0.0",
    ] {
        assert!(guard::off_limits(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "100.63.255.255",
        "100.128.0.1",
        "203.0.113.5",
        "8.8.8.8",
        "2001:db8::1",
    ] {
        assert!(!guard::off_limits(ip.parse().unwrap()), "{ip}");
    }
}

#[tokio::test]
async fn a_name_that_leads_to_a_private_address_is_never_connected_to() {
    let script = b"[Script Info]\n".to_vec();
    let fake = start(Setup {
        files: HashMap::from([("/attach/plain".to_owned(), script)]),
        ..Setup::default()
    })
    .await;
    let port = Url::parse(&fake.base).unwrap().port().unwrap();
    // The answer names a host that, when looked up, is this machine: where the fake is.
    let feed = fake.feed_looking_up(&[("cdn.example.org", "127.0.0.1")]);
    let url = Url::parse(&format!("http://cdn.example.org:{port}/attach/plain")).unwrap();
    let hosts = HashSet::from([origin(&url)]);
    let err = feed
        .download(&url, &hosts, 1024)
        .await
        .unwrap_err()
        .to_string();
    assert!(fake.asked().is_empty(), "{:?}", fake.asked());
    assert!(err.starts_with("the feed:"), "{err}");
}

#[tokio::test]
async fn through_the_proxy_a_name_that_leads_to_a_private_address_is_never_asked_for() {
    use crate::proxy::{Kind, Service, testing};
    let fake = start(Setup::default()).await;
    let (at, seen) = testing::http_proxy("[Script Info]").await;
    let setup = crate::proxy::Setup {
        at: Some(testing::proxy(Kind::Http, at)),
        through: vec![Service::StyledSubtitles],
    };
    let feed = fake.feed_looking_up(&[
        ("cdn.example.org", "10.0.0.5"),
        ("files.example.org", "203.0.113.7"),
    ]);
    let get = |host: &str| Url::parse(&format!("http://{host}/attach/plain")).unwrap();
    let hosts: HashSet<String> = ["cdn.example.org", "files.example.org", "gone.example.org"]
        .iter()
        .map(|h| origin(&get(h)))
        .collect();
    let (results, _) = testing::with(setup, async {
        let mut results = Vec::new();
        for host in ["cdn.example.org", "gone.example.org", "files.example.org"] {
            results.push(feed.download(&get(host), &hosts, 1024).await);
        }
        results
    })
    .await;
    let private = results[0].as_ref().unwrap_err().to_string();
    assert!(private.contains("private network"), "{private}");
    assert!(
        results[1].is_err(),
        "a name that can't be looked up is refused"
    );
    // A public name goes through the proxy, which is what makes the two refusals mean anything.
    assert_eq!(results[2].as_ref().unwrap(), b"[Script Info]");
    let requests = seen.lock().unwrap().requests.clone();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].contains("files.example.org"), "{requests:?}");
    assert!(fake.asked().is_empty());
}

#[tokio::test]
async fn through_the_proxy_a_host_the_firewall_refuses_isnt_even_looked_up() {
    use crate::outgoing::Purpose;
    use crate::proxy::{Kind, Service, testing};
    let fake = start(Setup::default()).await;
    let (at, seen) = testing::http_proxy("[Script Info]").await;
    let setup = crate::proxy::Setup {
        at: Some(testing::proxy(Kind::Http, at)),
        through: vec![Service::StyledSubtitles],
    };
    // Neither name can be looked up, so an error that says so means a lookup was tried.
    let feed = fake.feed();
    let get = |host: &str| Url::parse(&format!("http://{host}/attach/plain")).unwrap();
    let hosts = HashSet::from([
        origin(&get("refused.example.org")),
        origin(&get("allowed.example.org")),
    ]);
    let allowed = [(
        Purpose::Service(Service::StyledSubtitles),
        "allowed.example.org",
    )];
    let ((refused, looked_up), _) = testing::with(
        setup,
        crate::firewall::testing::allowing(&allowed, async {
            (
                feed.download(&get("refused.example.org"), &hosts, 1024)
                    .await,
                feed.download(&get("allowed.example.org"), &hosts, 1024)
                    .await,
            )
        }),
    )
    .await;
    let refused = refused.unwrap_err().to_string();
    assert!(!refused.contains("looked up"), "{refused}");
    assert!(refused.contains("firewall"), "{refused}");
    let looked_up = looked_up.unwrap_err().to_string();
    assert!(looked_up.contains("couldn't be looked up"), "{looked_up}");
    assert!(seen.lock().unwrap().requests.is_empty());
    assert!(fake.asked().is_empty());
}

#[tokio::test]
async fn a_redirect_to_the_same_host_on_another_port_is_refused() {
    let other = start(Setup {
        files: HashMap::from([("/attach/plain".to_owned(), b"elsewhere".to_vec())]),
        ..Setup::default()
    })
    .await;
    let fake = start(Setup {
        files: HashMap::from([(
            "/moved".to_owned(),
            format!("redirect:{}/attach/plain", other.base).into_bytes(),
        )]),
        ..Setup::default()
    })
    .await;
    let url = Url::parse(&format!("{}/moved", fake.base)).unwrap();
    let hosts = HashSet::from([fake.base.clone()]);
    assert!(fake.feed().download(&url, &hosts, 1024).await.is_err());
    assert_eq!(fake.asked(), ["get /moved"]);
    assert!(other.asked().is_empty());
}

/// The CRC-32 xz's headers carry.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn xz_asking_for_a_huge_dictionary_is_refused() {
    let mut packed = xz(b"tiny");
    assert_eq!(unpack(&packed, 1024).unwrap(), b"tiny");
    // The block header, after the stream's 12 bytes: its size, flags, any sizes, then the LZMA2
    // filter (0x21) with one byte of properties, the dictionary's size.
    let start = 12;
    let size = (usize::from(packed[start]) + 1) * 4;
    let flags = packed[start + 1];
    let mut at = start + 2;
    for present in [0x40, 0x80] {
        if flags & present != 0 {
            while packed[at] & 0x80 != 0 {
                at += 1;
            }
            at += 1;
        }
    }
    assert_eq!(packed[at..at + 2], [0x21, 0x01]);
    packed[at + 2] = 36; // a 1 GiB dictionary, for a file of four bytes
    let crc = crc32(&packed[start..start + size - 4]);
    packed[start + size - 4..start + size].copy_from_slice(&crc.to_le_bytes());
    assert!(unpack(&packed, 1024).is_err());
}
