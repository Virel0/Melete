use axum::http::{Request, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::books::archive::testing::zip;
use crate::books::epub::testing::epub;

/// The routes over a books library (1) and a comics library (2), an admin and Alice, who isn't.
struct Rig {
    app: Router,
    pool: SqlitePool,
    dir: tempfile::TempDir,
    admin: String,
    alice: String,
    alice_id: i64,
}

async fn rig() -> Rig {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    for (id, kind) in [(1, "books"), (2, "comics"), (3, "movies")] {
        let path = dir.path().join(kind);
        std::fs::create_dir(&path).unwrap();
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(kind)
            .bind(kind)
            .bind(path.to_string_lossy().into_owned())
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut tokens = Vec::new();
    for (name, admin) in [("admin", true), ("alice", false)] {
        let user = auth::testing::user(&pool, name, admin).await;
        let (_, token) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
            .await
            .unwrap();
        tokens.push((user.id, token));
    }
    let (alice_id, alice) = tokens.pop().unwrap();
    let (_, admin) = tokens.pop().unwrap();
    Rig {
        app: routes(pool.clone(), dir.path().join("sent"), Arc::default()),
        pool,
        dir,
        admin,
        alice,
        alice_id,
    }
}

impl Rig {
    async fn ask(&self, token: &str, method: &str, uri: &str, body: Body) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    async fn send(&self, token: &str, name: &str, file: Vec<u8>) -> (StatusCode, Value) {
        let uri = format!("/api/v1/books/uploads?name={name}");
        self.ask(token, "POST", &uri, file.into()).await
    }

    /// Sends the file as the admin, then adds it as `details` say.
    async fn add(&self, name: &str, file: Vec<u8>, details: Value) -> (StatusCode, Value) {
        let (status, seen) = self.send(&self.admin, name, file).await;
        assert_eq!(status, StatusCode::OK, "{seen}");
        self.add_sent(seen["id"].as_str().unwrap(), details).await
    }

    async fn add_sent(&self, id: &str, details: Value) -> (StatusCode, Value) {
        let uri = format!("/api/v1/books/uploads/{id}");
        let body = details.to_string().into();
        self.ask(&self.admin, "POST", &uri, body).await
    }

    fn waiting(&self) -> usize {
        std::fs::read_dir(self.dir.path().join("sent")).map_or(0, Iterator::count)
    }

    /// Every file and folder in a library's folder, by its path there.
    fn in_library(&self, name: &str) -> Vec<String> {
        fn walk(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path.strip_prefix(root).unwrap();
                out.push(rel.to_string_lossy().into_owned());
                if path.is_dir() {
                    walk(root, &path, out);
                }
            }
        }
        let root = self.dir.path().join(name);
        let mut out = Vec::new();
        walk(&root, &root, &mut out);
        out.sort();
        out
    }
}

fn made(write: impl FnOnce(&std::path::Path)) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("made");
    write(&path);
    std::fs::read(path).unwrap()
}

fn dune() -> Vec<u8> {
    made(|path| {
        epub(
            path,
            "<dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator>",
            &[],
        );
    })
}

/// The start of a PNG 8 pixels wide and 12 tall, which says its size.
const PAGE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x08\0\0\0\x0c\x08\0\0\0\0";

fn cbz(info: &str) -> Vec<u8> {
    let xml = format!("<?xml version=\"1.0\"?><ComicInfo>{info}</ComicInfo>");
    let files: [(&str, &[u8]); 2] = [("001.png", PAGE), ("ComicInfo.xml", xml.as_bytes())];
    made(|path| zip(path, &files))
}

fn book(title: &str, author: &str) -> Value {
    json!({"library_id": 1, "title": title, "author": author, "series": null, "volume": null})
}

fn comic(series: &str, volume: Option<&str>) -> Value {
    json!({"library_id": 2, "title": null, "author": null, "series": series, "volume": volume})
}

/// Checks `value` has just the fields the API's document gives `schema`.
fn has_shape(schema: &str, value: &Value) {
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let fields = |v: &Value| {
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let documented = &spec["components"]["schemas"][schema]["properties"];
    assert_eq!(fields(documented), fields(value), "{schema}");
}

#[tokio::test]
async fn a_book_says_what_it_is_and_goes_where_its_sender_says() {
    let r = rig().await;
    let (_, options) = r
        .ask(&r.admin, "GET", "/api/v1/books/uploads", Body::empty())
        .await;
    has_shape("BookUploadOptions", &options);
    has_shape("BookUploadLibrary", &options["libraries"][0]);
    assert_eq!(options["allowed"], true);
    assert_eq!(options["libraries"].as_array().unwrap().len(), 2);

    let (status, seen) = r.send(&r.admin, "whatever.EPUB", dune()).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    has_shape("BookUpload", &seen);
    assert_eq!(seen["title"], "Dune");
    assert_eq!(seen["author"], "Frank Herbert");
    assert_eq!(
        (&seen["kind"], &seen["format"]),
        (&json!("book"), &json!("epub"))
    );
    assert!(r.in_library("books").is_empty(), "nothing before it's said");

    let id = seen["id"].as_str().unwrap();
    let (status, added) = r
        .add_sent(id, book(" Dune:  Part/One ", "Frank Herbert"))
        .await;
    assert_eq!(status, StatusCode::OK, "{added}");
    has_shape("BookUploadAdded", &added);
    let there = r.in_library("books");
    assert_eq!(there.len(), 3, "{there:?}");
    assert!(there[2].starts_with("Frank Herbert/Dune") && there[2].ends_with(".epub"));
    let placed = std::fs::read(r.dir.path().join("books").join(&there[2])).unwrap();
    assert!(placed == dune());
    assert_eq!(r.waiting(), 0);
    let (status, _) = r.add_sent(id, book("Dune", "Frank Herbert")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_file_that_isnt_what_its_name_says_is_refused_and_not_kept() {
    let r = rig().await;
    let locked: (&str, &[u8]) = (
        "META-INF/encryption.xml",
        br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><EncryptedData xmlns="http://www.w3.org/2001/04/xmlenc#"><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes256-cbc"/><CipherData><CipherReference URI="OEBPS/text/c1.xhtml"/></CipherData></EncryptedData></encryption>"#,
    );
    let copy_protected = made(|p| epub(p, "<dc:title>Dune</dc:title>", &[locked]));
    for (name, file, why) in [
        ("a.exe", b"MZ".to_vec(), "only EPUB"),
        ("epub", dune(), "only EPUB"),
        ("a.epub", Vec::new(), "empty"),
        ("a.epub", b"\x7fELF\x02\x01".to_vec(), "a program"),
        ("a.epub", cbz(""), "can't be read"),
        ("a.epub", copy_protected, "copy protected"),
        ("a.cbz", made(|p| zip(p, &[("a.txt", b"x")])), "no images"),
        (
            "a.pdf",
            crate::books::pdf::testing::ENCRYPTED.to_vec(),
            "locked",
        ),
    ] {
        let (status, said) = r.send(&r.admin, name, file).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {said}");
        let said = said["error"].as_str().unwrap().to_owned();
        assert!(said.contains(why), "{name}: {said}");
        assert!(!said.contains("sent/"), "names the server's folder: {said}");
        assert_eq!(r.waiting(), 0, "{name}");
    }
}

#[tokio::test]
async fn a_comic_joins_its_series_folder_as_its_volume() {
    let r = rig().await;
    let (_, seen) = r
        .send(
            &r.admin,
            "x.cbz",
            cbz("<Series>Berserk</Series><Number>3</Number>"),
        )
        .await;
    assert_eq!(
        (&seen["series"], &seen["volume"]),
        (&json!("Berserk"), &json!("3"))
    );
    assert_eq!(seen["kind"], "comic");
    let (_, named) = r.send(&r.admin, "Berserk%20v04.cbz", cbz("")).await;
    assert_eq!(
        (&named["series"], &named["volume"]),
        (&json!("Berserk"), &json!("4"))
    );

    let id = seen["id"].as_str().unwrap();
    for (details, why) in [
        (comic(" ", Some("3")), "needs its series"),
        (comic("Berserk", Some("three")), "volume is a number"),
        (
            book("Berserk", "Kentaro Miura"),
            "doesn't go in a books library",
        ),
        (
            json!({"library_id": 3, "series": "Berserk"}),
            "no books or comics",
        ),
        (
            json!({"library_id": 2, "series": "../.."}),
            "letter or digit",
        ),
    ] {
        let (status, said) = r.add_sent(id, details).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{said}");
        assert!(said["error"].as_str().unwrap().contains(why), "{said}");
    }
    assert_eq!(
        r.add_sent(id, comic("Berserk", Some("3"))).await.0,
        StatusCode::OK
    );
    assert_eq!(r.in_library("comics"), ["Berserk", "Berserk/Volume 03.cbz"]);

    // The library has volume 10, in a folder named another way.
    sqlx::raw_sql(
        "INSERT INTO book_series (id, key, name) VALUES (1, 'vinlandsaga', 'Vinland Saga');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'series:vinlandsaga' || char(31) || '10', 'Vinland Saga 10', 1, '10', 10);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (2, 'Vinland Saga (2005)/10.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'Vinland Saga 10');",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let (status, said) = r
        .add("a.cbz", cbz(""), comic("vinland saga", Some("10")))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(said["error"].as_str().unwrap().contains("already"));
    let (status, _) = r
        .add("a.cbz", cbz(""), comic("Vinland Saga", Some("11.5")))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        r.in_library("comics")
            .contains(&"Vinland Saga (2005)/Volume 11.5.cbz".to_owned())
    );
}

#[tokio::test]
async fn a_cbr_is_opened_as_a_cbz_is_and_keeps_its_name() {
    let r = rig().await;
    let uri = "/api/v1/books/uploads";
    let (_, options) = r.ask(&r.admin, "GET", uri, Body::empty()).await;
    let formats = json!(["epub", "pdf", "cbz", "cbr", "cb7"]);
    assert_eq!(options["formats"], formats);
    let rar = |files: &[(&str, &[u8])]| crate::books::unpacked::testing::rar5(files);
    let info = b"<ComicInfo><Series>Berserk</Series><Number>5</Number></ComicInfo>";
    let file = rar(&[("001.png", PAGE), ("ComicInfo.xml", info)]);
    let (_, seen) = r.send(&r.admin, "x.cbr", file).await;
    assert_eq!(
        (&seen["format"], &seen["series"], &seen["volume"]),
        (&json!("cbr"), &json!("Berserk"), &json!("5"))
    );
    let id = seen["id"].as_str().unwrap();
    let (status, _) = r.add_sent(id, comic("Berserk", Some("5"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r.in_library("comics"), ["Berserk", "Berserk/Volume 05.cbr"]);
    let (status, said) = r.send(&r.admin, "a.cbr", rar(&[("a.txt", b"x")])).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(said["error"].as_str().unwrap().contains("no images"));
}

#[tokio::test]
async fn a_chapter_is_placed_as_one_beside_the_volume_of_its_number() {
    let r = rig().await;
    let (_, seen) = r.send(&r.admin, "Berserk%20c012.cbz", cbz("")).await;
    assert_eq!(
        (&seen["series"], &seen["volume"]),
        (&json!("Berserk"), &json!("c12"))
    );
    let id = seen["id"].as_str().unwrap();
    let (status, said) = r.add_sent(id, comic("Berserk", Some("c12"))).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let (status, said) = r.add("a.cbz", cbz(""), comic("Berserk", Some("12"))).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(
        r.in_library("comics"),
        [
            "Berserk",
            "Berserk/Chapter 012.cbz",
            "Berserk/Volume 12.cbz"
        ]
    );
}

#[tokio::test]
async fn a_file_thats_there_is_never_replaced_and_no_folder_leads_outside() {
    let r = rig().await;
    let books = r.dir.path().join("books");
    std::fs::create_dir_all(books.join("Frank Herbert/Dune")).unwrap();
    std::fs::write(books.join("Frank Herbert/Dune/Dune.epub"), b"theirs").unwrap();
    let (status, _) = r.add("a.epub", dune(), book("Dune", "Frank Herbert")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        std::fs::read(books.join("Frank Herbert/Dune/Dune.epub")).unwrap(),
        b"theirs"
    );
    let outside = r.dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, books.join("Mary Shelley")).unwrap();
    let (status, _) = r
        .add("a.epub", dune(), book("Frankenstein", "Mary Shelley"))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    assert_eq!(r.waiting(), 2, "both can still be put right");
}

#[tokio::test]
async fn someone_adds_files_only_once_an_admin_lets_them() {
    let r = rig().await;
    let (status, _) = r.send(&r.alice, "a.epub", dune()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(r.waiting(), 0);
    let people = "/api/v1/books/uploads/people";
    let one = format!("{people}/{}", r.alice_id);
    let yes = || Body::from(json!({"allowed": true}).to_string());
    assert_eq!(
        r.ask(&r.alice, "PUT", &one, yes()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        r.ask(&r.alice, "GET", people, Body::empty()).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, list) = r.ask(&r.admin, "GET", people, Body::empty()).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "admins always may");
    has_shape("BookUploadPerson", &list[0]);
    assert_eq!(list[0]["allowed"], false);
    assert_eq!(
        r.ask(&r.admin, "PUT", &one, yes()).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, seen) = r.send(&r.alice, "a.epub", dune()).await;
    assert_eq!(status, StatusCode::OK);

    // Nobody else adds or drops it, an admin included.
    let id = seen["id"].as_str().unwrap();
    assert_eq!(
        r.add_sent(id, book("Dune", "Frank Herbert")).await.0,
        StatusCode::NOT_FOUND
    );
    let uri = format!("/api/v1/books/uploads/{id}");
    assert_eq!(
        r.ask(&r.admin, "DELETE", &uri, Body::empty()).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        r.ask(&r.alice, "DELETE", &uri, Body::empty()).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(r.waiting(), 0);
}

#[tokio::test]
async fn nothing_is_added_to_a_library_whose_share_just_went() {
    let r = rig().await;
    let books = r.dir.path().join("books");
    sqlx::raw_sql(
        "INSERT INTO book_works (id, key, title) VALUES (1, 'emma', 'Emma');
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (1, 'Emma.epub', 'epub', 1, 1, 1, 1, 1, 1, 'Emma');",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    let details = json!({ "library_id": 1, "title": "Harbour", "author": "Ann" });
    let (status, said) = r.add("Harbour.epub", dune(), details).await;
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("may not be mounted")
    );
    assert_eq!(std::fs::read_dir(&books).unwrap().count(), 0);
}
