use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::access::{Restriction, set_restriction};

/// Books in library 1, comics in library 2 (category manga) and 3. Works: a book in a series,
/// one without, a comic of a series at 1 and 10.5 rated Teen, one unrated; a copy-protected
/// book, one that couldn't be read, a MOBI, a PDF and a missing book aren't listed.
const ROWS: &str = r#"
INSERT INTO libraries (id, name, kind, path, category) VALUES (1, 'books', 'books', '/b', NULL),
    (2, 'manga', 'comics', '/m', 'manga'), (3, 'comics', 'comics', '/c', NULL);
INSERT INTO book_people (id, key, name) VALUES (1, 'frankherbert', 'Frank Herbert'),
    (2, 'someoneelse', 'Someone Else'), (3, 'mangaka', 'Mangaka');
INSERT INTO book_series (id, key, name) VALUES (1, 'dunesaga', 'Dune Saga'),
    (2, 'somemanga', 'Some Manga');
INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
    (1, 'w1', 'Dune', 1, '1', 1), (2, 'w2', 'Alone', NULL, NULL, NULL),
    (3, 'w3', 'Some Manga 1', 2, '1', 1), (4, 'w4', 'Extra', 2, '10.5', 10.5),
    (5, 'w5', 'Unrated', NULL, NULL, NULL), (6, 'w6', 'Hidden', NULL, NULL, NULL);
INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
    first_seen_generation, seen_generation, read_version, work_id, title, published, language,
    pages, age_rating, drm, read_error, missing_since) VALUES
    (1, 1, 'dune.epub', 'epub', 1, 1, 1, 1, 1, 1, 'Dune', '1965-08-01', 'en', NULL, NULL, 0, NULL, NULL),
    (2, 1, 'alone.epub', 'epub', 1, 1, 1, 1, 1, 2, 'Alone', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (3, 2, 'v01.cbz', 'cbz', 1, 1, 1, 1, 1, 3, 'Some Manga 1', '2019', 'ja', 180, 13, 0, NULL, NULL),
    (4, 2, 'c10.5', 'images', 1, 1, 1, 1, 1, 4, 'Extra', NULL, NULL, 20, 13, 0, NULL, NULL),
    (5, 3, 'unrated.cbz', 'cbz', 1, 1, 1, 1, 1, 5, 'Unrated', NULL, NULL, 30, NULL, 0, NULL, NULL),
    (6, 1, 'locked.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 1, NULL, NULL),
    (7, 1, 'broken.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, 'bad', NULL),
    (8, 1, 'kindle.mobi', 'mobi', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (9, 1, 'dune.pdf', 'pdf', 1, 1, 1, 1, 1, 1, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, NULL),
    (10, 1, 'gone.epub', 'epub', 1, 1, 1, 1, 1, 6, 'Hidden', NULL, NULL, NULL, NULL, 0, NULL, 5);
-- Edition 4 was read before pages had sizes.
INSERT INTO book_pages (edition_id, number, name, width, height) VALUES (3, 0, 'p1.jpg', 10, 15),
    (4, 0, '01.jpg', NULL, NULL);
INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
    (1, 1, 'author', 0), (1, 2, 'author', 1), (1, 2, 'translator', 0), (3, 3, 'author', 0);
"#;

async fn get(app: &axum::Router, token: &str, uri: &str) -> (StatusCode, Value) {
    let request = Request::get(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn setup() -> (sqlx::SqlitePool, axum::Router, String) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(ROWS).execute(&pool).await.unwrap();
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let cache = std::env::temp_dir().join(format!("melete-books-{}", std::process::id()));
    (
        pool.clone(),
        super::routes(pool, cache, "ffmpeg".into()),
        token,
    )
}

#[tokio::test]
async fn lists_readable_editions_in_the_apps_shape() {
    let (_, app, token) = setup().await;
    let (status, body) = get(&app, &token, "/api/v1/books/library").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["2", "1", "3", "4", "5"]);
    assert_eq!(
        body[1],
        json!({
            "kind": "book", "id": "1", "series": "Dune Saga", "path": "api/v1/books/editions/1/",
            "volume": null, "year": 1965, "pages": null, "prepared": null, "title": "Dune",
            "author": "Frank Herbert", "position": 1, "words": null, "chapters": null,
            "number": "1", "authors": ["Frank Herbert", "Someone Else"], "format": "epub",
            "language": "en", "library_id": 1
        })
    );
    // A book in no series is its own.
    assert_eq!(body[0]["series"], "Alone");
    assert_eq!(body[0]["position"], Value::Null);
    assert_eq!(
        body[2],
        json!({
            "kind": "manga", "id": "3", "series": "Some Manga", "path": "api/v1/books/editions/3/",
            "volume": 1, "year": 2019, "pages": 180, "prepared": true, "title": "Some Manga 1",
            "author": "Mangaka", "position": null, "words": null, "chapters": null,
            "number": "1", "authors": ["Mangaka"], "format": "cbz", "language": "ja",
            "library_id": 2
        })
    );
    // Read before pages had sizes, it isn't readable until it's read again.
    assert_eq!(body[3]["prepared"], false);
    // 10.5 is no whole volume: its number says it.
    assert_eq!(
        (&body[3]["volume"], &body[3]["number"]),
        (&Value::Null, &json!("10.5"))
    );
}

/// `limit` keeps the first few, so a page can ask whether there's anything to read cheaply.
#[tokio::test]
async fn a_limit_keeps_the_first_editions() {
    let (_, app, token) = setup().await;
    let ids = |body: Value| -> Vec<String> {
        body.as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    for (uri, expected) in [
        ("/api/v1/books/library?limit=1", vec!["2"]),
        ("/api/v1/books/library?limit=3", vec!["2", "1", "3"]),
        ("/api/v1/books/library?limit=0", vec![]),
        (
            "/api/v1/books/library?limit=99",
            vec!["2", "1", "3", "4", "5"],
        ),
    ] {
        let (status, body) = get(&app, &token, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(ids(body), expected, "{uri}");
    }
    for wrong in ["-1", "x"] {
        let uri = format!("/api/v1/books/library?limit={wrong}");
        assert_eq!(
            get(&app, &token, &uri).await.0,
            StatusCode::BAD_REQUEST,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn a_restricted_reader_sees_only_their_libraries_and_ratings() {
    let (pool, app, token) = setup().await;
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let ids = |body: Value| -> Vec<String> {
        body.as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let restrict = |libraries: Option<Vec<i64>>, max_age: Option<i64>| {
        let pool = pool.clone();
        async move {
            set_restriction(&pool, reader, Some(&Restriction { libraries, max_age }))
                .await
                .unwrap();
        }
    };
    restrict(Some(vec![2, 3]), None).await;
    assert_eq!(
        ids(get(&app, &token, "/api/v1/books/library").await.1),
        ["3", "4", "5"]
    );
    // Rated for 13: too old at 12, and a comic without a rating is hidden too.
    restrict(None, Some(12)).await;
    assert!(ids(get(&app, &token, "/api/v1/books/library").await.1).is_empty());
    restrict(None, Some(13)).await;
    assert_eq!(
        ids(get(&app, &token, "/api/v1/books/library").await.1),
        ["3", "4"]
    );
    let (status, _) = get(&app, "wrong", "/api/v1/books/library").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// A JPEG `width` by `height`, made by ffmpeg.
fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.jpg");
    let status = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=s={width}x{height}"))
        .args(["-frames:v", "1"])
        .arg(&path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    std::fs::read(path).unwrap()
}

/// A comics library (category manga) holding one CBZ and one folder of pages, as a scan saw
/// them; the routes, a token, the pool, and the folders (kept while the test runs).
async fn comics() -> (
    axum::Router,
    String,
    sqlx::SqlitePool,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let library = tempfile::tempdir().unwrap();
    crate::books::archive::testing::zip(
        &library.path().join("v01.cbz"),
        &[("a/1.jpg", &jpeg(400, 600)), ("b/2.jpg", &jpeg(800, 600))],
    );
    std::fs::create_dir(library.path().join("c01")).unwrap();
    std::fs::write(library.path().join("c01/1.jpg"), jpeg(200, 900)).unwrap();
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path, category)
             VALUES (1, 'manga', 'comics', '{}', 'manga');
         INSERT INTO book_series (id, key, name) VALUES (1, 'somemanga', 'Some Manga');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order)
             VALUES (1, 'w1', 'Some Manga 1', 1, '1', 1), (2, 'w2', 'Strip', NULL, NULL, NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, published,
             pages, age_rating, cover) VALUES
             (1, 1, 'v01.cbz', 'cbz', 1, 1, 1, 1, 1, 1, 'Some Manga 1', '2019', 2, 13, 'a/1.jpg'),
             (2, 1, 'c01', 'images', 1, 1, 1, 1, 1, 2, 'Strip', NULL, 1, 13, '1.jpg');
         INSERT INTO book_pages (edition_id, number, name, double, chapter, width, height) VALUES
             (1, 0, 'a/1.jpg', 0, 'a', 400, 600), (1, 1, 'b/2.jpg', 1, 'b', 800, 600),
             (2, 0, '1.jpg', 0, NULL, 200, 900);",
        library.path().display()
    )))
    .execute(&pool)
    .await
    .unwrap();
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let cache = tempfile::tempdir().unwrap();
    let app = super::routes(pool.clone(), cache.path().to_path_buf(), "ffmpeg".into());
    (app, token, pool, library, cache)
}

/// The status, content type and body of a request.
async fn fetch(app: &axum::Router, token: &str, uri: &str) -> (StatusCode, String, Vec<u8>) {
    let request = Request::get(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let kind = response
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, kind, bytes.to_vec())
}

fn size_of(jpeg: &[u8]) -> (usize, usize) {
    let size = imagesize::blob_size(jpeg).unwrap();
    (size.width, size.height)
}

#[tokio::test]
async fn a_comics_manifest_gives_its_pages_sizes_direction_and_chapters() {
    let (app, token, ..) = comics().await;
    let (status, body) = get(&app, &token, "/api/v1/books/editions/1/manifest.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "@context": "https://readium.org/webpub-manifest/context.jsonld",
            "metadata": {
                "@type": "http://schema.org/ComicIssue",
                "conformsTo": "https://readium.org/webpub-manifest/profiles/divina",
                "title": "Some Manga 1", "series": "Some Manga", "position": 1, "number": "1",
                "published": 2019, "language": null, "readingProgression": "rtl",
                "numberOfPages": 2, "prepared": true
            },
            "links": [
                {"rel": "self", "href": "manifest.json", "type": "application/divina+json"},
                {"rel": "cover", "href": "cover.jpg", "type": "image/jpeg"}
            ],
            "readingOrder": [
                {"href": "p000.jpg", "type": "image/jpeg", "width": 400, "height": 600,
                 "properties": {"double": false}},
                {"href": "p001.jpg", "type": "image/jpeg", "width": 800, "height": 600,
                 "properties": {"page": "center", "double": true}}
            ],
            "toc": [
                {"number": null, "title": "a", "start": 0, "href": "p000.jpg"},
                {"number": null, "title": "b", "start": 1, "href": "p001.jpg"}
            ]
        })
    );
}

#[tokio::test]
async fn a_webtoon_is_marked_as_scrolled() {
    let (app, token, pool, ..) = comics().await;
    let layout = |id: i64| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let uri = format!("/api/v1/books/editions/{id}/manifest.json");
            get(&app, &token, &uri).await.1["metadata"]["layout"].clone()
        }
    };
    // By its pages' shape, or because its file says so; not by one tall page of two.
    assert_eq!(layout(2).await, json!("scrolled"));
    assert_eq!(layout(1).await, Value::Null);
    sqlx::query("UPDATE book_pages SET height = 900 WHERE edition_id = 1 AND number = 0")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(layout(1).await, Value::Null);
    sqlx::query("UPDATE book_editions SET subjects = '[\"Drama\", \"Long Strip\"]' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(layout(1).await, json!("scrolled"));
    // With exactly the fields the API document gives a webtoon's.
    let (_, body) = get(&app, &token, "/api/v1/books/editions/2/manifest.json").await;
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let documented = &spec["components"]["schemas"]["WebtoonMetadata"]["properties"];
    let keys = |of: &Value| {
        let mut keys: Vec<String> = of.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&body["metadata"]), keys(documented));
}

#[tokio::test]
async fn pages_and_covers_are_drawn_to_the_size_asked_and_cached() {
    let (app, token, _, _library, cache) = comics().await;
    let page = |uri: &'static str| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let (status, kind, body) = fetch(&app, &token, uri).await;
            assert_eq!(
                (status, kind.as_str()),
                (StatusCode::OK, "image/jpeg"),
                "{uri}"
            );
            size_of(&body)
        }
    };
    // Never larger than it is; smaller when asked, rounded up to a step.
    assert_eq!(page("/api/v1/books/editions/1/p000.jpg").await, (400, 600));
    assert_eq!(
        page("/api/v1/books/editions/1/p000.jpg?height=250").await,
        (200, 300)
    );
    assert_eq!(
        page("/api/v1/books/editions/1/p001.jpg?width=399").await,
        (400, 300)
    );
    assert_eq!(page("/api/v1/books/editions/1/cover.jpg").await, (400, 600));
    // A folder's page, a strip: by default no wider than a screen, so no smaller here.
    assert_eq!(page("/api/v1/books/editions/2/p000.jpg").await, (200, 900));
    let drawn = walkdir(cache.path());
    assert_eq!(drawn, 5, "each drawn page is cached");
    assert_eq!(page("/api/v1/books/editions/1/p000.jpg").await, (400, 600));
    assert_eq!(walkdir(cache.path()), drawn);

    for uri in [
        "/api/v1/books/editions/1/p002.jpg",
        "/api/v1/books/editions/1/p0.jpg",
        // Page 1 under another name: each page is cached under one name only.
        "/api/v1/books/editions/1/p0001.jpg",
        "/api/v1/books/editions/1/p00001.jpg",
        "/api/v1/books/editions/1/p+01.jpg",
        "/api/v1/books/editions/1/../../v01.cbz",
        "/api/v1/books/editions/1/a%2F1.jpg",
        "/api/v1/books/editions/9/p000.jpg",
        "/api/v1/books/editions/9/manifest.json",
    ] {
        let (status, ..) = fetch(&app, &token, uri).await;
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST,
            "{uri}: {status}"
        );
    }
    assert_eq!(walkdir(cache.path()), drawn, "nothing more is drawn");
}

#[tokio::test]
async fn a_page_that_cant_be_drawn_is_noted_and_not_read_again() {
    let (app, token, _, library, cache) = comics().await;
    let page = library.path().join("c01/1.jpg");
    let good = std::fs::read(&page).unwrap();
    std::fs::write(&page, b"not an image").unwrap();
    let uri = "/api/v1/books/editions/2/p000.jpg";
    assert_eq!(fetch(&app, &token, uri).await.0, StatusCode::NOT_FOUND);
    assert!(cache.path().join("2/1-1/p000.jpg.broken").exists());
    // Noted for this copy of the file: not read again while it's the same.
    std::fs::write(&page, good).unwrap();
    assert_eq!(fetch(&app, &token, uri).await.0, StatusCode::NOT_FOUND);
}

/// How many files are under `dir`.
fn walkdir(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.file_type().unwrap().is_dir() {
                    walkdir(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

#[tokio::test]
async fn pages_of_what_a_reader_may_not_see_are_not_served() {
    let (app, token, pool, ..) = comics().await;
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    set_restriction(
        &pool,
        reader,
        Some(&Restriction {
            libraries: None,
            max_age: Some(12),
        }),
    )
    .await
    .unwrap();
    for uri in [
        "/api/v1/books/editions/1/manifest.json",
        "/api/v1/books/editions/1/p000.jpg",
        "/api/v1/books/editions/1/panels/p000.json",
        "/api/v1/books/editions/1/cover.jpg",
    ] {
        assert_eq!(
            fetch(&app, &token, uri).await.0,
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
    assert_eq!(
        fetch(&app, "wrong", "/api/v1/books/editions/1/p000.jpg")
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

mod aloud;
mod art;
mod finished;
mod listen;
mod marks;
mod moods;
mod pace;
mod panels;
mod pdf;
mod progress;
mod text;

#[tokio::test]
async fn a_cbrs_pages_are_served_and_the_file_downloads_as_it_is() {
    let (app, token, pool, library, _cache) = comics().await;
    let rar = crate::books::unpacked::testing::rar5(&[
        ("a/1.jpg", &jpeg(400, 600)),
        ("b/2.jpg", &jpeg(800, 600)),
    ]);
    std::fs::write(library.path().join("v01.cbr"), &rar).unwrap();
    sqlx::query("UPDATE book_editions SET rel_path = 'v01.cbr', format = 'cbr' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let at = "/api/v1/books/editions/1";
    for (page, size) in [("p001.jpg", (800, 600)), ("p000.jpg", (400, 600))] {
        let (status, kind, bytes) = fetch(&app, &token, &format!("{at}/{page}")).await;
        assert_eq!((status, kind.as_str()), (StatusCode::OK, "image/jpeg"));
        assert_eq!(size_of(&bytes), size);
    }
    let (status, kind, bytes) = fetch(&app, &token, "/api/v1/books/opds/editions/1/download").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kind, "application/vnd.comicbook-rar");
    assert_eq!(bytes, rar);
}
