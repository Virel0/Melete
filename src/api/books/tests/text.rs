//! A book's manifest, chapters and images, from an EPUB a real scan read.

use super::*;
use crate::books::archive::testing::zip;

const CONTAINER: &[u8] = br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

const OPF: &str = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Dune</dc:title>
    <dc:creator>Frank Herbert</dc:creator><dc:language>en</dc:language></metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="text/c1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/c2.xhtml" media-type="application/xhtml+xml"/>
    <item id="map" href="images/map.jpg" media-type="image/jpeg"/>
    <item id="cover" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>
  </manifest>
  <spine><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"#;

const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>
    <li><a href="text/c1.xhtml">Arrakis</a></li><li><a href="text/c2.xhtml">Muad'Dib</a></li></ol></nav></body></html>"#;

const C1: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><script>alert(1)</script></head>
<body><h1>Book <i>One</i></h1><p onclick="x()">A beginning is a <em>very</em> delicate time.</p>
<img src="../images/map.jpg"/><img src="https://example.com/spy.gif"/><hr/><p>Then.</p></body></html>"#;

const C2: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Fear is the mind-killer.</p></body></html>"#;

/// The EPUB's files, with `extra` ones.
pub(super) fn files(extra: &[(&'static str, &'static [u8])]) -> Vec<(&'static str, Vec<u8>)> {
    let mut files = vec![
        ("META-INF/container.xml", CONTAINER.to_vec()),
        ("OEBPS/content.opf", OPF.as_bytes().to_vec()),
        ("OEBPS/nav.xhtml", NAV.as_bytes().to_vec()),
        ("OEBPS/text/c1.xhtml", C1.as_bytes().to_vec()),
        ("OEBPS/text/c2.xhtml", C2.as_bytes().to_vec()),
        ("OEBPS/images/map.jpg", jpeg(2000, 1000)),
        ("OEBPS/images/cover.jpg", jpeg(300, 450)),
    ];
    files.extend(extra.iter().map(|(n, b)| (*n, b.to_vec())));
    files
}

pub(super) fn write(path: &std::path::Path, files: &[(&str, Vec<u8>)]) {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    zip(path, &files);
}

/// A books library holding Dune, scanned; the routes, a token, the pool and the folders.
pub(super) async fn book() -> (
    axum::Router,
    String,
    sqlx::SqlitePool,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let library = tempfile::tempdir().unwrap();
    write(&library.path().join("Dune.epub"), &files(&[]));
    let pool = crate::db::open_in_memory().await;
    let config = crate::library::LibraryConfig {
        name: "books".into(),
        kind: crate::library::LibraryKind::Books,
        path: library.path().to_path_buf(),
    };
    let books = crate::library::sync_config(&pool, &[config])
        .await
        .unwrap()
        .remove(0);
    crate::library::books::scan(&pool, &books).await.unwrap();
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let cache = tempfile::tempdir().unwrap();
    let app = super::super::routes(pool.clone(), cache.path().to_path_buf(), "ffmpeg".into());
    (app, token, pool, library, cache)
}

#[tokio::test]
async fn a_books_manifest_lists_its_chapters_with_words_and_images() {
    let (app, token, ..) = book().await;
    let (_, library) = get(&app, &token, "/api/v1/books/library").await;
    assert_eq!(
        (&library[0]["words"], &library[0]["chapters"]),
        (&json!(14), &json!(2))
    );
    let (status, manifest) = get(&app, &token, "/api/v1/books/editions/1/manifest.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        manifest,
        json!({
            "@context": "https://readium.org/webpub-manifest/context.jsonld",
            "metadata": {
                "@type": "http://schema.org/Book",
                "conformsTo": "https://readium.org/webpub-manifest/profiles/epub",
                "title": "Dune", "author": "Frank Herbert", "authors": ["Frank Herbert"],
                "series": null, "position": null, "number": null, "published": null,
                "language": "en", "readingProgression": "ltr", "words": 14,
                "numberOfChapters": 2
            },
            "links": [
                {"rel": "self", "href": "manifest.json", "type": "application/webpub+json"},
                {"rel": "cover", "href": "cover.jpg", "type": "image/jpeg"}
            ],
            "readingOrder": [
                {"href": "chapters/c000.json", "type": "application/json", "title": "Arrakis"},
                {"href": "chapters/c001.json", "type": "application/json", "title": "Muad'Dib"}
            ],
            "toc": [
                {"href": "chapters/c000.json", "title": "Arrakis", "words": 10, "images": 1},
                {"href": "chapters/c001.json", "title": "Muad'Dib", "words": 4, "images": 0}
            ]
        })
    );
}

#[tokio::test]
async fn chapters_are_clean_blocks_and_images_are_drawn_from_the_book() {
    let (app, token, _pool, _library, cache) = book().await;
    let (status, chapter) = get(&app, &token, "/api/v1/books/editions/1/chapters/c000.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        chapter,
        json!({
            "title": "Arrakis",
            "blocks": [
                {"t": "h", "x": "Book \u{1}One\u{2}", "src": null, "w": null, "h": null},
                {"t": "p", "x": "A beginning is a \u{1}very\u{2} delicate time.", "src": null, "w": null, "h": null},
                {"t": "img", "x": null, "src": "images/i000.jpg", "w": 1400, "h": 700},
                {"t": "break", "x": null, "src": null, "w": null, "h": null},
                {"t": "p", "x": "Then.", "src": null, "w": null, "h": null}
            ],
            "cut": false
        })
    );
    let (status, kind, body) =
        fetch(&app, &token, "/api/v1/books/editions/1/images/i000.jpg").await;
    assert_eq!((status, kind.as_str()), (StatusCode::OK, "image/jpeg"));
    assert_eq!(size_of(&body), (1400, 700));
    let (_, _, body) = fetch(
        &app,
        &token,
        "/api/v1/books/editions/1/images/i000.jpg?width=250",
    )
    .await;
    assert_eq!(size_of(&body), (300, 150));
    // The cover is the second image the book lists.
    let (_, _, body) = fetch(&app, &token, "/api/v1/books/editions/1/images/i001.jpg").await;
    assert_eq!(size_of(&body), (300, 450));
    let drawn = walkdir(cache.path());
    for uri in [
        "/api/v1/books/editions/1/chapters/c002.json",
        "/api/v1/books/editions/1/chapters/c0.json",
        "/api/v1/books/editions/1/chapters/c0000.json",
        "/api/v1/books/editions/1/images/i002.jpg",
        "/api/v1/books/editions/1/images/i0.jpg",
        "/api/v1/books/editions/1/images/i0000.jpg",
        "/api/v1/books/editions/1/images/..%2Fcover.jpg",
        // A book has no pages; a comic's pages are no book's.
        "/api/v1/books/editions/1/p000.jpg",
    ] {
        let (status, ..) = fetch(&app, &token, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
    assert_eq!(walkdir(cache.path()), drawn, "nothing more is drawn");
}

#[tokio::test]
async fn a_book_that_became_copy_protected_is_not_opened() {
    let (app, token, _pool, library, _cache) = book().await;
    write(
        &library.path().join("Dune.epub"),
        &files(&[("META-INF/rights.xml", b"<rights/>")]),
    );
    for uri in [
        "/api/v1/books/editions/1/chapters/c000.json",
        "/api/v1/books/editions/1/images/i000.jpg",
    ] {
        assert_eq!(
            fetch(&app, &token, uri).await.0,
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn a_books_text_is_not_served_to_who_may_not_see_it() {
    let (app, token, pool, ..) = book().await;
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    // A book carries no rating, so with an age limit it's hidden.
    set_restriction(
        &pool,
        reader,
        Some(&Restriction {
            libraries: None,
            max_age: Some(18),
        }),
    )
    .await
    .unwrap();
    for uri in [
        "/api/v1/books/editions/1/manifest.json",
        "/api/v1/books/editions/1/chapters/c000.json",
        "/api/v1/books/editions/1/images/i000.jpg",
        "/api/v1/books/editions/1/cover.jpg",
    ] {
        assert_eq!(
            fetch(&app, &token, uri).await.0,
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
}

/// The book's files with `name` holding `contents` instead, and without `dropped`.
pub(super) fn changed(
    name: &str,
    contents: Option<Vec<u8>>,
    dropped: &str,
) -> Vec<(&'static str, Vec<u8>)> {
    files(&[])
        .into_iter()
        .filter(|(n, _)| *n != dropped)
        .map(|(n, b)| match &contents {
            Some(c) if n == name => (n, c.clone()),
            _ => (n, b),
        })
        .collect()
}

#[tokio::test]
async fn an_image_missing_from_the_book_is_left_out_of_its_chapter() {
    let (app, token, _pool, library, _cache) = book().await;
    write(
        &library.path().join("Dune.epub"),
        &changed("", None, "OEBPS/images/map.jpg"),
    );
    let (status, chapter) = get(&app, &token, "/api/v1/books/editions/1/chapters/c000.json").await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<&str> = chapter["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["t"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["h", "p", "break", "p"]);
}

#[tokio::test]
async fn a_chapter_is_cut_at_its_most_blocks() {
    let (app, token, _pool, library, _cache) = book().await;
    let breaks = "<hr/>".repeat(25_000);
    let c2 = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Fear.</p>{breaks}</body></html>"#
    );
    write(
        &library.path().join("Dune.epub"),
        &changed("OEBPS/text/c2.xhtml", Some(c2.into_bytes()), ""),
    );
    let (status, chapter) = get(&app, &token, "/api/v1/books/editions/1/chapters/c001.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(chapter["blocks"].as_array().unwrap().len(), 20_000);
    assert_eq!(chapter["blocks"][0]["x"], "Fear.");
    assert_eq!(chapter["cut"], true);
}
