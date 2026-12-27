use super::*;
use serde_json::json;

#[test]
fn require_an_identifiable_book_and_the_whole_chapter_list() {
    let raw = json!({"schema":1,"container":"mp4","duration_ns":2000000000,"start_ns":0,
        "bit_rate":79000,"chapters":[
            {"start_ns":0,"end_ns":1000000000,"title":"One"},
            {"start_ns":1000000000,"end_ns":2000000000,"title":"Two"}
        ],"attachments":[],"tags":{"album":"  Book  ","artist":"Author"},
        "streams":[{"index":0,"id":1,"codec":"aac","default":true,"forced":false,
            "duration_ns":2000000000,"details":{"kind":"audio","channels":2,"sample_rate":48000,"speakers":6,"profile":"aac_lc"}},
            {"index":1,"id":2,"codec":"movtext","default":false,"forced":false,
            "duration_ns":2000000000,"details":{"kind":"other"}}]});
    let bytes = serde_json::to_vec(&raw).unwrap();
    assert_eq!(accept(&bytes, Kind::Mp4).unwrap().1["album"], "Book");
    assert!(accept(&bytes, Kind::Flac).is_none());
    for (field, value) in [
        ("/schema", json!(2)),
        ("/tags/artist", json!(" ")),
        ("/tags/album", json!("")),
        ("/chapters/0/start_ns", json!(1)),
        ("/chapters/1/start_ns", json!(999000000)),
        ("/chapters/0/end_ns", json!(500000000)),
        ("/chapters/1/end_ns", json!(1999000000)),
        ("/chapters/1/title", Value::Null),
        ("/streams/0/details/speakers", json!(1)),
        ("/streams/1/duration_ns", json!(1999000000)),
        ("/streams/1/index", json!(0)),
        ("/streams/1/codec", json!("subrip")),
        ("/streams", json!([raw["streams"][0]])),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(field).unwrap() = value;
        assert!(
            accept(&serde_json::to_vec(&changed).unwrap(), Kind::Mp4).is_none(),
            "{field}"
        );
    }
}

#[tokio::test]
async fn preserve_fallback_errors_and_decline_staged_links() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("part");
    let link = dir.path().join("link");
    std::fs::write(&file, b"source").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let missing = dir.path().join("absent");
    assert!(matches!(
        prefer(&missing, &file, Kind::Mp4, async {
            Err(ProbeError::TimedOut)
        })
        .await,
        Err(ProbeError::TimedOut)
    ));
    assert!(matches!(
        prefer(&missing, &link, Kind::Mp4, async {
            panic!("followed a link")
        })
        .await,
        Err(ProbeError::Unreadable(_))
    ));
}

#[tokio::test]
async fn only_a_link_in_the_library_is_left_to_the_reference() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Book.m4b");
    let link = dir.path().join("Linked.m4b");
    std::fs::write(&file, b"source").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(library_link(&link, &link).await);
    assert!(!library_link(&file, &file).await);
    // A staged part is known by the name it will have.
    assert!(!library_link(&link, Path::new("Linked.m4b")).await);
}

#[tokio::test]
#[ignore = "needs FFmpeg and MELETE_TEST_PIERIA with book-source"]
async fn checked_staged_book_matches_chapters_and_import_tags() {
    let dir = tempfile::tempdir().unwrap();
    let program = std::env::var_os("MELETE_TEST_PIERIA").unwrap();
    let path = dir.path().join("title.melete-part");
    std::fs::write(dir.path().join("meta"),";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n").unwrap();
    for (format, kind) in [("mp4", Kind::Mp4), ("flac", Kind::Flac)] {
        let mut cmd = Command::new("ffmpeg");
        cmd.current_dir(dir.path()).args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=r=48000:d=2",
        ]);
        if format == "mp4" {
            cmd.args(["-i", "meta", "-map_chapters", "1", "-c:a", "aac"]);
        }
        assert!(
            cmd.args([
                "-metadata",
                "album=Book",
                "-metadata",
                "artist=Author",
                "-metadata",
                "composer=Narrator",
                "-f",
                format
            ])
            .arg(&path)
            .status()
            .await
            .unwrap()
            .success()
        );
        let (expected, mut tags) = probe_tagged(Path::new("ffprobe"), &path).await.unwrap();
        for key in [
            "major_brand",
            "minor_version",
            "compatible_brands",
            "encoder",
        ] {
            tags.remove(key);
        }
        let actual = prefer(Path::new(&program), &path, kind, async {
            panic!("unexpected fallback")
        })
        .await
        .unwrap();
        assert_eq!(actual, (expected, tags));
    }
}
