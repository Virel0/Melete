use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;

const BASE: &str = "https://archive.example";

fn found(id: &str) -> Found {
    Found {
        id: id.into(),
        title: "Salt Roads".into(),
        creator: Some("Renn, Odile, 1801-1870".into()),
        language: Some("eng".into()),
        infohash: Some("fb1775f28c6c4884f3db6f505c3c947dd0c1abe3".into()),
    }
}

/// An item's file list: each file's name and whether it was uploaded, its torrent among them.
fn files(id: &str, list: &[(&str, bool)]) -> String {
    let mut files: Vec<Value> = list
        .iter()
        .map(|(name, uploaded)| {
            let source = if *uploaded { "original" } else { "derivative" };
            json!({"name": name, "source": source, "size": "1000"})
        })
        .collect();
    files.push(json!({"name": format!("{id}_archive.torrent"), "source": "metadata"}));
    json!({"files": files, "metadata": {"identifier": id}}).to_string()
}

fn read(list: &[(&str, bool)], category: i64) -> Option<Item> {
    parse_archive_item(&files("salt", list), &found("salt"), category, BASE)
}

#[test]
fn reads_a_search_answer() {
    let answer = json!({"response": {"numFound": 5, "docs": [
        {"identifier": "saltroads00renn", "title": "Salt Roads", "language": "eng",
         "creator": ["Renn, Odile, 1801-1870", "Someone, Else, ill"],
         "btih": "FB1775F28C6C4884F3DB6F505C3C947DD0C1ABE3"},
        {"identifier": "salt-2", "title": ["Salt", "Roads"], "btih": "not a hash"},
        {"identifier": "../../etc", "title": "Salt"},
        {"identifier": "untitled"},
        {"title": "No id"}
    ]}})
    .to_string();
    let items = parse_archive(&answer).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0].creator.as_deref(),
        Some("Renn, Odile, 1801-1870, Someone, Else, ill")
    );
    assert_eq!(
        items[0].infohash.as_deref(),
        Some("fb1775f28c6c4884f3db6f505c3c947dd0c1abe3")
    );
    assert_eq!(items[1].title, "Salt, Roads");
    assert_eq!((&items[1].creator, &items[1].infohash), (&None, &None));
    assert!(matches!(parse_archive("{}"), Err(Error::Malformed(_))));
    assert!(matches!(parse_archive("<html>"), Err(Error::Malformed(_))));
}

#[test]
fn an_uploaded_epub_is_one_and_a_scans_isnt() {
    let item = read(&[("a.epub", true), ("a_text.txt", false)], 7020).unwrap();
    assert_eq!(
        item.title,
        "Salt Roads - Renn, Odile, 1801-1870 [EPUB] [eng]"
    );
    assert_eq!(
        item.download_url.as_deref(),
        Some("https://archive.example/download/salt/salt_archive.torrent")
    );
    assert_eq!(item.size, Some(2000));
    // Made of the scan by machine: the PDF of its pages is the book.
    let scan = read(
        &[("a_jp2.zip", true), ("a.pdf", false), ("a.epub", false)],
        7020,
    )
    .unwrap();
    assert!(scan.title.contains("[PDF]"), "{}", scan.title);
    // Which of two is the book can't be told.
    assert_eq!(read(&[("a.epub", true), ("b.epub", true)], 7020), None);
    assert_eq!(read(&[("a.pdf", true), ("b.pdf", true)], 7020), None);
    assert_eq!(read(&[("a.txt", true)], 7020), None);
}

#[test]
fn a_comic_is_what_was_uploaded() {
    let comic = read(&[("v02.cbz", true), ("v02.pdf", false)], 7030).unwrap();
    assert!(comic.title.contains("[CBZ]"), "{}", comic.title);
    assert_eq!(comic.categories, [7030]);
    assert_eq!(read(&[("v02.txt", true)], 7030), None);
}

#[test]
fn an_item_that_isnt_free_or_has_no_torrent_or_is_huge_is_left_out() {
    let item = found("salt");
    let read = |json: &str| parse_archive_item(json, &item, 7020, BASE);
    let lent = files("salt", &[("a.epub", true)])
        .replace(r#""name":"a.epub""#, r#""name":"a.epub","private":"true""#);
    assert!(lent.contains("private"));
    assert_eq!(read(&lent), None);
    assert_eq!(read(&files("other", &[("a.epub", true)])), None);
    let huge = files("salt", &[("a.epub", true)]).replace("1000", "3000000000");
    assert_eq!(read(&huge), None);
    assert_eq!(read("{}"), None);
}

#[test]
fn what_its_asked_is_only_words() {
    assert_eq!(
        question(Some("Odile Renn: \"Salt\" OR (Road's) -x"), false),
        "(title:\"Odile\" OR creator:\"Odile\") AND (title:\"Renn\" OR creator:\"Renn\") AND \
         (title:\"Salt\" OR creator:\"Salt\") AND (title:\"OR\" OR creator:\"OR\") AND \
         (title:\"Road's\" OR creator:\"Road's\") AND (title:\"x\" OR creator:\"x\") AND \
         mediatype:texts AND format:\"Archive BitTorrent\" AND \
         format:(EPUB OR \"Text PDF\" OR \"Image Container PDF\") AND \
         NOT access-restricted-item:true"
    );
    assert!(question(None, true).starts_with("mediatype:texts"));
    assert!(question(None, true).contains("Comic Book ZIP"));
}

#[tokio::test]
async fn a_search_reads_the_shortest_names_files_and_a_comics_volumes_only() {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let asked = log.clone();
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        asked.lock().unwrap().push(uri.path().to_owned());
        async move {
            match uri.path() {
                "/advancedsearch.php" => json!({"response": {"docs": [
                    {"identifier": "long", "title": "Salt Roads and other tales of the coast"},
                    {"identifier": "short", "title": "Salt Roads", "creator": "Odile Renn"},
                    {"identifier": "vol", "title": "Salt Roads Volume 02"}
                ]}})
                .to_string(),
                "/metadata/short" => files("short", &[("a.epub", true)]),
                "/metadata/vol" => files("vol", &[("a.cbz", true)]),
                _ => json!({}).to_string(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = Client::new().unwrap();
    let endpoint = Endpoint {
        url: &url,
        api_key: "",
    };
    let search = async |cat, q| {
        log.lock().unwrap().clear();
        let mut params = vec![("t", "search"), ("cat", cat)];
        params.extend(q);
        let found = client
            .search_as(Kind::Archive, &endpoint, &params)
            .await
            .unwrap();
        let titles: Vec<String> = found.into_iter().map(|i| i.title).collect();
        (titles, log.lock().unwrap().join(" "))
    };
    let (books, asked) = search("7020", Some(("q", "Odile Renn Salt Roads"))).await;
    assert_eq!(books, ["Salt Roads - Odile Renn [EPUB]"]);
    assert_eq!(
        asked,
        "/advancedsearch.php /metadata/short /metadata/vol /metadata/long"
    );
    let (comics, asked) = search("7030", Some(("q", "Salt Roads"))).await;
    assert_eq!(comics, ["Salt Roads Volume 02 [CBZ]"]);
    assert_eq!(asked, "/advancedsearch.php /metadata/vol");
    let (newest, asked) = search("7020,7030", None).await;
    assert_eq!((newest.len(), asked.as_str()), (3, "/advancedsearch.php"));
}
