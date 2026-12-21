//! The OPDS 1.2 (Atom) catalogues.

use axum::http::{StatusCode, header};

use super::{basic, fixture, send};

const CATALOG: &str = "/api/v1/books/opds/v1.2/catalog.xml";
const FEED: &str = "/api/v1/books/opds/v1.2/publications.xml";

/// The answer to `uri` as text, checked to be of `media_type` and well-formed XML.
async fn xml(
    app: &axum::Router,
    uri: &str,
    signed: &[(&'static str, String)],
    media_type: &str,
) -> String {
    let (status, headers, body) = send(app, uri, signed, &[]).await;
    assert_eq!(status, StatusCode::OK, "{uri}");
    assert_eq!(headers[header::CONTENT_TYPE], media_type);
    let text = String::from_utf8(body.to_vec()).unwrap();
    let mut reader = quick_xml::Reader::from_str(&text);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(err) => panic!("{uri} isn't well-formed: {err}\n{text}"),
        }
    }
    text
}

const NAVIGATION: &str = "application/atom+xml;profile=opds-catalog;kind=navigation";
const ACQUISITION: &str = "application/atom+xml;profile=opds-catalog;kind=acquisition";

#[tokio::test]
async fn the_atom_catalogue_shows_the_same_shelves_and_how_to_search() {
    let f = fixture().await;
    let bob = xml(&f.app, CATALOG, &f.bob, NAVIGATION).await;
    for shelf in ["new", "books", "comics"] {
        assert!(
            bob.contains(&format!(
                r#"href="publications.xml?kind={shelf}" type="{ACQUISITION}""#
            )),
            "{shelf}: {bob}"
        );
    }
    assert!(bob.contains(
        r#"<link rel="search" href="search.xml" type="application/opensearchdescription+xml"/>"#
    ));
    assert!(bob.contains(&format!(
        r#"<link rel="search" href="publications.xml?query={{searchTerms}}" type="{ACQUISITION}"/>"#
    )));
    let alice = xml(&f.app, CATALOG, &f.alice, NAVIGATION).await;
    assert!(alice.contains("<title>Comics</title>"));
    assert!(!alice.contains("<title>Books</title>"), "{alice}");
    let search = xml(
        &f.app,
        "/api/v1/books/opds/v1.2/search.xml",
        &f.bob,
        "application/opensearchdescription+xml",
    )
    .await;
    assert!(search.contains(&format!(
        r#"<Url type="{ACQUISITION}" template="publications.xml?query={{searchTerms}}"/>"#
    )));
}

#[tokio::test]
async fn an_atom_shelf_lists_each_file_with_its_cover_and_what_it_is() {
    let f = fixture().await;
    let books = xml(&f.app, &format!("{FEED}?kind=books"), &f.bob, ACQUISITION).await;
    assert_eq!(books.matches("<entry>").count(), 2, "{books}");
    assert!(books.contains("<opensearch:totalResults>2</opensearch:totalResults>"));
    let dune = &books[books.find("<title>Dune</title>").unwrap()..];
    let dune = &dune[..dune.find("</entry>").unwrap()];
    for part in [
        "<id>urn:isbn:9780441013593</id>",
        "<author><name>Frank Herbert</name></author>",
        "<dc:language>en</dc:language>",
        "<dc:issued>1965</dc:issued>",
        r#"<category term="Dune Saga" label="Dune Saga, 1"/>"#,
        r#"<link rel="http://opds-spec.org/acquisition" href="../editions/1/download" type="application/epub+zip"/>"#,
        r#"<link rel="http://opds-spec.org/image" href="../editions/1/cover.jpg" type="image/jpeg"/>"#,
    ] {
        assert!(dune.contains(part), "{part} not in {dune}");
    }
    let alone = &books[books.find("<title>Alone</title>").unwrap()..];
    let alone = &alone[..alone.find("</entry>").unwrap()];
    assert!(alone.contains("<id>urn:melete:edition:2</id>"));
    assert!(alone.contains(r#"type="application/pdf"/>"#));
    assert!(!alone.contains("opds-spec.org/image"), "{alone}");
    let comics = xml(
        &f.app,
        &format!("{FEED}?kind=comics"),
        &f.alice,
        ACQUISITION,
    )
    .await;
    assert!(comics.contains("<title>100% Manga</title>"));
    assert!(comics.contains(r#"type="application/vnd.comicbook+zip"/>"#));
    let none = xml(&f.app, &format!("{FEED}?kind=books"), &f.alice, ACQUISITION).await;
    assert_eq!(none.matches("<entry>").count(), 0);
}

#[tokio::test]
async fn an_atom_search_is_written_safely_and_pages_on() {
    let f = fixture().await;
    let found = xml(
        &f.app,
        &format!("{FEED}?query=%3C%26saga"),
        &f.bob,
        ACQUISITION,
    )
    .await;
    assert!(
        found.contains("<title>Found for “&lt;&amp;saga”</title>"),
        "{found}"
    );
    assert!(found.contains(r#"href="publications.xml?kind=new&amp;query=%3C%26saga""#));
    for n in 0..60 {
        sqlx::query(
            "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title, age_rating)
             VALUES (1, ?, 'epub', 1, 1, 1, 1, 1, 2, ?, 0)",
        )
        .bind(format!("more/{n}.epub"))
        .bind(format!("More & more {n:02}"))
        .execute(&f.pool)
        .await
        .unwrap();
    }
    let first = xml(
        &f.app,
        &format!("{FEED}?kind=books&query=more"),
        &f.bob,
        ACQUISITION,
    )
    .await;
    assert!(first.contains("<title>More &amp; more 00</title>"));
    assert!(first.contains(
        r#"<link rel="next" href="publications.xml?kind=books&amp;query=more&amp;page=2""#
    ));
    let second = xml(
        &f.app,
        &format!("{FEED}?kind=books&query=more&page=2"),
        &f.bob,
        ACQUISITION,
    )
    .await;
    assert_eq!(second.matches("<entry>").count(), 10);
    assert!(second.contains("<opensearch:startIndex>51</opensearch:startIndex>"));
    assert!(
        second
            .contains(r#"<link rel="previous" href="publications.xml?kind=books&amp;query=more""#)
    );
    assert!(!second.contains(r#"rel="next""#));
}

#[tokio::test]
async fn the_atom_catalogue_takes_a_reading_key_never_the_password() {
    let f = fixture().await;
    let (status, headers, _) = send(&f.app, CATALOG, &basic("alice", &f.alice_password), &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(headers.contains_key(header::WWW_AUTHENTICATE));
}
