use std::sync::{Arc, Mutex};

use super::*;

const SEARCH: &str = include_str!("../../../tests/fixtures/ebookbay/search.html");
const NONE: &str = include_str!("../../../tests/fixtures/ebookbay/none.html");
const RELEASE: &str = include_str!("../../../tests/fixtures/ebookbay/release.html");

fn listed(category: i64) -> Listed {
    Listed {
        title: "Salt Roads (Coast 1) - Odile Renn".into(),
        path: "/salt-roads-coast-1-odile-renn/".into(),
        category,
    }
}

#[test]
fn reads_a_search_page() {
    let found = parse_ebookbay(SEARCH).unwrap();
    let kinds: Vec<(&str, &str, i64)> = found
        .iter()
        .map(|l| (l.title.as_str(), l.path.as_str(), l.category))
        .collect();
    assert_eq!(
        kinds,
        [
            (
                "415 Created Series - Various",
                "/415-created-series-various/",
                7020
            ),
            // By what it's under, not its tags.
            (
                "Salt Roads (Coast 1) - Odile Renn",
                "/salt-roads-coast-1-odile-renn/",
                7020
            ),
            // On this site whatever host its link names.
            ("Salt Roads #1", "/salt-roads-1/", 7030),
            ("Salt Roads & Other Tales", "/salt-roads-read-aloud/", 3030),
        ]
    );
    assert_eq!(parse_ebookbay(NONE).unwrap(), []);
    assert!(matches!(
        parse_ebookbay("<html><h1>Down for a while</h1></html>"),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn reads_a_releases_own_page() {
    let item = parse_ebookbay_release(RELEASE, &listed(7020)).unwrap();
    // One EPUB beside a MOBI is an EPUB.
    assert_eq!(
        item.title,
        "Salt Roads (Coast 1) - Odile Renn [EPUB] [English]"
    );
    assert_eq!(
        item.infohash.as_deref(),
        Some("34af55aaf735483dc3dde29bf8e0b8ae8647db53")
    );
    assert_eq!(item.size, Some(2_181_038));
    assert_eq!((item.seeders, item.peers), (None, None), "not today's");
    assert_eq!(item.categories, [7020]);
    let magnet = item.download_url.unwrap();
    assert_eq!(
        crate::deluge::magnet_hash(&magnet).as_deref(),
        Some("34af55aaf735483dc3dde29bf8e0b8ae8647db53")
    );
    assert!(magnet.contains("tr=udp%3A%2F%2Fother.example%3A80%2Fannounce"));
    assert!(magnet.contains("opentrackr.org") && !magnet.contains("javascript"));
}

#[test]
fn a_page_without_a_hash_or_with_several_books_is_left_out() {
    let no_hash = RELEASE.replace("34AF55AAF735483DC3DDE29BF8E0B8AE8647DB53", "none");
    assert_eq!(parse_ebookbay_release(&no_hash, &listed(7020)), None);
    let several = RELEASE.replace("Renn.mobi 1.18", "Renn 2.epub 1.18");
    assert_eq!(parse_ebookbay_release(&several, &listed(7020)), None);
    // One file isn't named; its format is what the page says.
    let start = RELEASE.find("<tr><td colspan='2'>This is a Multi").unwrap();
    let end = RELEASE.find("<tr><td>Combined File Size:").unwrap();
    let one = format!("{}{}", &RELEASE[..start], &RELEASE[end..])
        .replace("Combined File Size:", "File Size:")
        .replace("EPUB MOBI", "PDF")
        .replace("Language: English", "Language: French");
    let item = parse_ebookbay_release(&one, &listed(7020)).unwrap();
    assert_eq!(
        item.title,
        "Salt Roads (Coast 1) - Odile Renn [PDF] [French]"
    );
    assert_eq!(item.size, Some(2_181_038));
}

/// A stand-in for the site: its URL, and what it was asked.
async fn site() -> (String, Arc<Mutex<Vec<String>>>) {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let asked = log.clone();
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        let path = uri.to_string();
        asked.lock().unwrap().push(path.clone());
        async move {
            match path.as_str() {
                "/salt-roads-coast-1-odile-renn/" => RELEASE,
                p if p == "/" || p.starts_with("/?s=") => SEARCH,
                _ => NONE,
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, log)
}

#[tokio::test]
async fn a_search_reads_only_the_closest_releases_pages() {
    let (url, log) = site().await;
    let client = Client::new().unwrap();
    let endpoint = Endpoint {
        url: &url,
        api_key: "",
    };
    let found = client
        .search_as(
            Kind::Ebookbay,
            &endpoint,
            &[
                ("t", "search"),
                ("cat", "7020"),
                ("q", "Odile Renn Salt Roads"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        *log.lock().unwrap(),
        [
            "/?s=odile+renn+salt+roads",
            "/salt-roads-coast-1-odile-renn/"
        ]
    );
    // Without a query: its newest by name, to see that it answers.
    log.lock().unwrap().clear();
    let newest = client
        .search_as(
            Kind::Ebookbay,
            &endpoint,
            &[("t", "search"), ("cat", "3030,7020,7030")],
        )
        .await
        .unwrap();
    assert_eq!(newest.len(), 4);
    assert!(newest.iter().all(|i| i.download_url.is_none()));
    assert_eq!(*log.lock().unwrap(), ["/"]);
}

#[tokio::test]
async fn a_link_can_never_lead_to_another_site() {
    let (url, log) = site().await;
    let client = Client::new().unwrap();
    let html = page(&client, &url, "//elsewhere.example/release/", &[])
        .await
        .unwrap();
    assert_eq!(html, NONE);
    assert_eq!(*log.lock().unwrap(), ["//elsewhere.example/release/"]);
}
