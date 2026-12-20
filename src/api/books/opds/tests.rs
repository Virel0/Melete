use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use crate::auth::{make_reading_key, testing};

/// Books (library 1): Dune's EPUB (series Dune Saga, Frank Herbert, with a cover) and Alone's
/// PDF, a MOBI and a copy-protected EPUB that aren't listed. Comics (2): Saga's CBZ, "100%
/// Manga"'s CBZ, a folder of images that isn't. Audiobooks (3): one, not listed. Bob sees
/// everything; alice only the comics.
const ROWS: &str = r#"
INSERT INTO book_people (id, key, name) VALUES (1, 'frankherbert', 'Frank Herbert');
INSERT INTO book_series (id, key, name) VALUES (1, 'dunesaga', 'Dune Saga');
INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
    (1, 'w1', 'Dune', 1, '1', 1), (2, 'w2', 'Other', NULL, NULL, NULL);
INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
    first_seen_generation, seen_generation, read_version, work_id, title, isbn, language,
    published, cover, age_rating, drm) VALUES
    (1, 1, 'Dune.epub', 'epub', 1, 1, 1, 1, 1, 1, 'Dune', '9780441013593', 'en', '1965',
        'cover.jpg', 0, 0),
    (2, 1, 'Alone.pdf', 'pdf', 1, 1, 1, 1, 1, 2, 'Alone', NULL, NULL, NULL, NULL, 0, 0),
    (3, 1, 'Kindle.mobi', 'mobi', 1, 1, 1, 1, 1, 2, 'Kindle', NULL, NULL, NULL, NULL, 0, 0),
    (4, 1, 'Locked.epub', 'epub', 1, 1, 1, 1, 1, 2, 'Locked', NULL, NULL, NULL, NULL, 0, 1),
    (5, 2, 'Saga v01.cbz', 'cbz', 1, 1, 1, 1, 1, 2, 'Saga v01', NULL, NULL, NULL, NULL, 0, 0),
    (6, 2, 'Folder', 'images', 1, 1, 1, 1, 1, 2, 'Folder', NULL, NULL, NULL, NULL, 0, 0),
    (7, 2, '100.cbz', 'cbz', 1, 1, 1, 1, 1, 2, '100% Manga', NULL, NULL, NULL, NULL, 0, 0),
    (8, 3, 'Heard.m4b', 'm4b', 1, 1, 1, 1, 1, 2, 'Heard', NULL, NULL, NULL, NULL, 0, 0);
INSERT INTO book_credits (edition_id, person_id, role, position) VALUES (1, 1, 'author', 0);
"#;

/// The bytes of Dune's EPUB.
const DUNE: &[u8] = b"PK the bytes of Dune";

struct Fixture {
    pool: sqlx::SqlitePool,
    app: Router,
    _dir: tempfile::TempDir,
    bob: Vec<(&'static str, String)>,
    alice: Vec<(&'static str, String)>,
    alice_password: String,
}

fn basic(user: &str, typed: &str) -> Vec<(&'static str, String)> {
    let pair = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{typed}"));
    vec![("authorization", format!("Basic {pair}"))]
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    for (id, kind) in [(1, "books"), (2, "comics"), (3, "audiobooks")] {
        let root = dir.path().join(kind);
        std::fs::create_dir_all(&root).unwrap();
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(kind)
            .bind(kind)
            .bind(root.to_string_lossy())
            .execute(&pool)
            .await
            .unwrap();
    }
    std::fs::write(dir.path().join("books/Dune.epub"), DUNE).unwrap();
    std::fs::write(dir.path().join("books/Kindle.mobi"), b"mobi").unwrap();
    std::fs::create_dir_all(dir.path().join("comics/Folder")).unwrap();
    sqlx::raw_sql(ROWS).execute(&pool).await.unwrap();
    let bob = testing::user(&pool, "bob", false).await;
    let (alice, alice_password) = testing::user_with_password(&pool, "alice", false).await;
    let comics_only = crate::access::Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, alice.id, Some(&comics_only))
        .await
        .unwrap();
    let (_, bob_key) = make_reading_key(&pool, bob.id, "Kobo").await.unwrap();
    let (_, alice_key) = make_reading_key(&pool, alice.id, "Kobo").await.unwrap();
    Fixture {
        app: super::super::routes(pool.clone(), dir.path().join("cache"), "ffmpeg".into()),
        pool,
        _dir: dir,
        bob: basic("bob", &bob_key),
        alice: basic("alice", &alice_key),
        alice_password,
    }
}

async fn send(
    app: &Router,
    uri: &str,
    signed: &[(&'static str, String)],
    extra: &[(&'static str, &str)],
) -> (StatusCode, HeaderMap, Bytes) {
    let mut request = Request::get(uri);
    for (name, value) in signed {
        request = request.header(*name, value);
    }
    for (name, value) in extra {
        request = request.header(*name, *value);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    (
        parts.status,
        parts.headers,
        body.collect().await.unwrap().to_bytes(),
    )
}

/// A feed, checked to be OPDS.
async fn feed(app: &Router, uri: &str, signed: &[(&'static str, String)]) -> Value {
    let (status, headers, body) = send(app, uri, signed, &[]).await;
    assert_eq!(status, StatusCode::OK, "{uri}");
    assert_eq!(headers[header::CONTENT_TYPE], "application/opds+json");
    serde_json::from_slice(&body).unwrap()
}

fn titles(feed: &Value) -> Vec<&str> {
    feed["publications"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["metadata"]["title"].as_str().unwrap())
        .collect()
}

/// The href of `feed`'s link `rel`, if it has one.
fn href<'a>(feed: &'a Value, rel: &str) -> Option<&'a str> {
    feed["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["rel"] == rel)
        .map(|l| l["href"].as_str().unwrap())
}

const CATALOG: &str = "/api/v1/books/opds/v2/catalog.json";
const FEED: &str = "/api/v1/books/opds/v2/publications.json";

#[tokio::test]
async fn the_catalogue_shows_the_shelves_a_person_has_something_on() {
    let f = fixture().await;
    let shelves = |catalog: &Value| -> Vec<(String, String)> {
        catalog["navigation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| {
                (
                    n["title"].as_str().unwrap().into(),
                    n["href"].as_str().unwrap().into(),
                )
            })
            .collect()
    };
    let bob = feed(&f.app, CATALOG, &f.bob).await;
    assert_eq!(
        shelves(&bob),
        [
            ("Newest".into(), "publications.json?kind=new".into()),
            ("Books".into(), "publications.json?kind=books".into()),
            ("Comics".into(), "publications.json?kind=comics".into()),
        ]
    );
    let search = bob["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["rel"] == "search");
    assert_eq!(search.unwrap()["href"], "publications.json{?query}");
    assert_eq!(search.unwrap()["templated"], true);
    let alice = feed(&f.app, CATALOG, &f.alice).await;
    let alice: Vec<String> = shelves(&alice).into_iter().map(|(t, _)| t).collect();
    assert_eq!(alice, ["Newest", "Comics"]);
}

#[tokio::test]
async fn a_shelf_lists_only_files_a_reader_opens_and_only_what_its_person_may_see() {
    let f = fixture().await;
    let books = feed(&f.app, &format!("{FEED}?kind=books"), &f.bob).await;
    assert_eq!(titles(&books), ["Alone", "Dune"]);
    assert_eq!(books["metadata"]["numberOfItems"], 2);
    let dune = &books["publications"][1];
    assert_eq!(dune["metadata"]["@type"], "http://schema.org/Book");
    assert_eq!(dune["metadata"]["identifier"], "urn:isbn:9780441013593");
    assert_eq!(dune["metadata"]["author"][0]["name"], "Frank Herbert");
    assert_eq!(
        dune["metadata"]["belongsTo"]["series"][0]["name"],
        "Dune Saga"
    );
    assert_eq!(dune["metadata"]["belongsTo"]["series"][0]["position"], 1.0);
    assert_eq!(dune["links"][0]["rel"], "http://opds-spec.org/acquisition");
    assert_eq!(dune["links"][0]["href"], "../editions/1/download");
    assert_eq!(dune["links"][0]["type"], "application/epub+zip");
    assert_eq!(dune["images"][0]["href"], "../editions/1/cover.jpg");
    let alone = &books["publications"][0];
    assert_eq!(alone["links"][0]["type"], "application/pdf");
    assert_eq!(alone["images"], serde_json::json!([]));
    let newest = feed(&f.app, FEED, &f.bob).await;
    assert_eq!(titles(&newest), ["100% Manga", "Saga v01", "Alone", "Dune"]);
    let comics = feed(&f.app, &format!("{FEED}?kind=comics"), &f.alice).await;
    assert_eq!(titles(&comics), ["100% Manga", "Saga v01"]);
    assert_eq!(
        comics["publications"][0]["metadata"]["@type"],
        "http://schema.org/ComicIssue"
    );
    assert_eq!(
        comics["publications"][0]["links"][0]["type"],
        "application/vnd.comicbook+zip"
    );
    let none = feed(&f.app, &format!("{FEED}?kind=books"), &f.alice).await;
    assert_eq!(titles(&none), Vec::<&str>::new());
    assert_eq!(none["metadata"]["numberOfItems"], 0);
    let (status, _, _) = send(&f.app, &format!("{FEED}?kind=films"), &f.bob, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_search_finds_titles_series_and_authors_taking_its_words_as_they_are() {
    let f = fixture().await;
    let found = |query: &'static str, who: &'static str| {
        let signed = if who == "bob" {
            f.bob.clone()
        } else {
            f.alice.clone()
        };
        let app = f.app.clone();
        async move {
            let feed = feed(&app, &format!("{FEED}?query={query}"), &signed).await;
            titles(&feed)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(found("herbert", "bob").await, ["Dune"]);
    assert_eq!(found("SAGA", "bob").await, ["Saga v01", "Dune"]);
    assert_eq!(found("%25", "bob").await, ["100% Manga"]);
    assert_eq!(found("_", "bob").await, Vec::<String>::new());
    assert_eq!(found("herbert", "alice").await, Vec::<String>::new());
    let books = feed(&f.app, &format!("{FEED}?kind=books&query=saga"), &f.bob).await;
    assert_eq!(titles(&books), ["Dune"]);
    assert_eq!(books["metadata"]["title"], "Found for “saga”");
}

#[tokio::test]
async fn a_long_shelf_comes_fifty_to_a_page() {
    let f = fixture().await;
    for n in 0..120 {
        sqlx::query(
            "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title, age_rating)
             VALUES (1, ?, 'epub', 1, 1, 1, 1, 1, 2, ?, 0)",
        )
        .bind(format!("more/{n}.epub"))
        .bind(format!("More {n:03}"))
        .execute(&f.pool)
        .await
        .unwrap();
    }
    let first = feed(&f.app, &format!("{FEED}?kind=books&query=more"), &f.bob).await;
    assert_eq!(first["publications"].as_array().unwrap().len(), 50);
    assert_eq!(first["metadata"]["numberOfItems"], 120);
    assert_eq!(first["metadata"]["itemsPerPage"], 50);
    assert_eq!(
        href(&first, "next"),
        Some("publications.json?kind=books&query=more&page=2")
    );
    assert_eq!(href(&first, "previous"), None);
    assert_eq!(
        href(&first, "last"),
        Some("publications.json?kind=books&query=more&page=3")
    );
    let last = feed(
        &f.app,
        &format!("{FEED}?kind=books&query=more&page=3"),
        &f.bob,
    )
    .await;
    assert_eq!(titles(&last).first(), Some(&"More 100"));
    assert_eq!(last["publications"].as_array().unwrap().len(), 20);
    assert_eq!(last["metadata"]["currentPage"], 3);
    assert_eq!(href(&last, "next"), None);
    assert_eq!(
        href(&last, "previous"),
        Some("publications.json?kind=books&query=more&page=2")
    );
    let past = feed(
        &f.app,
        &format!("{FEED}?kind=books&query=more&page=9"),
        &f.bob,
    )
    .await;
    assert_eq!(titles(&past), Vec::<&str>::new());
    assert_eq!(
        href(&past, "previous"),
        Some("publications.json?kind=books&query=more&page=3")
    );
    let spaced = feed(&f.app, &format!("{FEED}?query=a%20b%26c"), &f.bob).await;
    assert_eq!(
        href(&spaced, "self"),
        Some("publications.json?kind=new&query=a%20b%26c")
    );
}

#[tokio::test]
async fn a_download_is_the_file_named_for_its_title_with_ranges() {
    let f = fixture().await;
    let download = "/api/v1/books/opds/editions/1/download";
    let (status, headers, body) = send(&f.app, download, &f.bob, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], DUNE);
    assert_eq!(headers[header::CONTENT_TYPE], "application/epub+zip");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"Dune.epub\"; filename*=UTF-8''Dune.epub"
    );
    let (status, _, body) = send(&f.app, download, &f.bob, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(&body[..], b"PK");
    // Not alice's to see; not a file a catalogue lists.
    let (status, _, _) = send(&f.app, download, &f.alice, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for id in [3, 6, 8] {
        let uri = format!("/api/v1/books/opds/editions/{id}/download");
        let (status, _, _) = send(&f.app, &uri, &f.bob, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "edition {id}");
    }
    // Listed, but its file isn't there.
    let (status, _, _) = send(
        &f.app,
        "/api/v1/books/opds/editions/2/download",
        &f.bob,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The account's password is never a way in.
    let password = basic("alice", &f.alice_password);
    let uri = "/api/v1/books/opds/editions/5/download";
    let (status, headers, _) = send(&f.app, uri, &password, &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(headers.contains_key(header::WWW_AUTHENTICATE));
    let (status, _, _) = send(&f.app, CATALOG, &[], &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_cover_is_only_for_an_edition_with_one_its_person_may_see() {
    let f = fixture().await;
    for (id, signed) in [(1, &f.alice), (2, &f.bob), (3, &f.bob)] {
        let uri = format!("/api/v1/books/opds/editions/{id}/cover.jpg");
        let (status, _, _) = send(&f.app, &uri, signed, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "edition {id}");
    }
}

#[test]
fn a_downloads_name_is_its_title_plainly_and_exactly() {
    assert_eq!(
        super::super::pages::disposition("Dune: Messiah/2 «Ω»", "epub"),
        "attachment; filename=\"Dune_ Messiah_2 ___.epub\"; \
         filename*=UTF-8''Dune%3A%20Messiah%2F2%20%C2%AB%CE%A9%C2%BB.epub"
    );
    assert_eq!(
        super::super::pages::disposition("...", "pdf"),
        "attachment; filename=\"book.pdf\"; filename*=UTF-8''....pdf"
    );
}

mod atom;
mod pse;
