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
    let other = "http://localhost:9/elsewhere/sub.xz";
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
            {"id": 22, "url": "attach/22.xz", "info": {"name": "nameless type.otf"}}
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
        HashSet::from(["127.0.0.1".to_owned(), "localhost".to_owned()])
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
    let hosts = HashSet::from(["127.0.0.1".to_owned()]);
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
