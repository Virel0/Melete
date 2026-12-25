use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use base64::Engine;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, key_md5, testing};
use crate::koreader::partial_md5;

/// A comics library (1) with Saga's CBZ of three pages, a books library (2) with Dune's EPUB,
/// and alice, who may see only the comics, with a reading key.
struct Fixture {
    pool: SqlitePool,
    app: Router,
    _dir: tempfile::TempDir,
    key: String,
    password: String,
    saga: String,
    dune: String,
}

async fn fixture() -> Fixture {
    let pool = crate::db::open_in_memory().await;
    let dir = tempfile::tempdir().unwrap();
    for (id, kind, rel, format, edition) in [
        (1, "comics", "Saga v01.cbz", "cbz", 1),
        (2, "books", "Dune.epub", "epub", 2),
    ] {
        let root = dir.path().join(kind);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(rel), format!("the bytes of {rel}")).unwrap();
        let size = std::fs::metadata(root.join(rel)).unwrap().len() as i64;
        sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(kind)
            .bind(kind)
            .bind(root.to_string_lossy())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO book_works (id, key, title) VALUES (?, ?, 'x')")
            .bind(edition)
            .bind(rel)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title, age_rating)
             VALUES (?, ?, ?, ?, ?, 0, 1, 1, 1, ?, 'x', 0)",
        )
        .bind(edition)
        .bind(id)
        .bind(rel)
        .bind(format)
        .bind(size)
        .bind(edition)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO book_pages (edition_id, number, name) VALUES
             (1, 0, 'a.jpg'), (1, 1, 'b.jpg'), (1, 2, 'c.jpg')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (alice, password) = testing::user_with_password(&pool, "alice", false).await;
    let everything_but_books = crate::access::Restriction {
        libraries: Some(vec![1]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, alice.id, Some(&everything_but_books))
        .await
        .unwrap();
    let (_, key) = auth::make_reading_key(&pool, alice.id, "Kobo")
        .await
        .unwrap();
    // Named already, as a fill started by an earlier sync would have.
    crate::koreader::fill(&pool).await.unwrap();
    let saga = partial_md5(&dir.path().join("comics/Saga v01.cbz")).unwrap();
    let dune = partial_md5(&dir.path().join("books/Dune.epub")).unwrap();
    Fixture {
        app: routes(pool.clone(), Arc::default()),
        pool,
        _dir: dir,
        key,
        password,
        saga,
        dune,
    }
}

/// Signed in as KOReader does: the user name and the MD5 of what was typed as the password.
fn koreader(user: &str, typed: &str) -> Vec<(&'static str, String)> {
    vec![
        ("x-auth-user", user.to_owned()),
        ("x-auth-key", key_md5(typed)),
    ]
}

/// Signed in as an OPDS reader does: HTTP Basic.
fn basic(user: &str, typed: &str) -> Vec<(&'static str, String)> {
    let pair = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{typed}"));
    vec![("authorization", format!("Basic {pair}"))]
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    signed: &[(&'static str, String)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    for (name, value) in signed {
        request = request.header(*name, value);
    }
    let request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn place(document: &str, progress: &str, percentage: f64) -> Value {
    json!({ "document": document, "progress": progress, "percentage": percentage,
            "device": "Kobo", "device_id": "K1" })
}

#[tokio::test]
async fn a_reading_key_signs_koreader_in_and_the_password_never_does() {
    let f = fixture().await;
    let auth = "/api/v1/koreader/users/auth";
    let (status, body) = send(&f.app, "GET", auth, &koreader("alice", &f.key), None).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "authorized": "OK" }))
    );
    assert_eq!(
        send(&f.app, "GET", auth, &basic("Alice", &f.key), None)
            .await
            .0,
        StatusCode::OK
    );
    // The account's password, over Basic or as KOReader sends it, is refused.
    for signed in [basic("alice", &f.password), koreader("alice", &f.password)] {
        assert_eq!(
            send(&f.app, "GET", auth, &signed, None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    // Nothing at all asks for Basic.
    let request = Request::builder().uri(auth).body(Body::empty()).unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(
        response.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .starts_with("Basic ")
    );
}

#[tokio::test]
async fn a_revoked_key_is_refused() {
    let f = fixture().await;
    let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let id = auth::reading_keys(&f.pool, alice).await.unwrap()[0].id;
    assert!(auth::revoke_reading_key(&f.pool, alice, id).await.unwrap());
    let (status, _) = send(
        &f.app,
        "GET",
        "/api/v1/koreader/users/auth",
        &koreader("alice", &f.key),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_keys_are_slowed_down_as_sign_ins_are() {
    let f = fixture().await;
    let auth = "/api/v1/koreader/users/auth";
    for _ in 0..5 {
        let (status, _) = send(&f.app, "GET", auth, &basic("alice", "not the key"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Locked now, the right key too, until the window passes.
    let (status, _) = send(&f.app, "GET", auth, &basic("alice", &f.key), None).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn a_comics_page_is_synced_both_ways_with_the_reader_app() {
    let f = fixture().await;
    let signed = koreader("alice", &f.key);
    let progress = "/api/v1/koreader/syncs/progress";
    let (status, body) = send(
        &f.app,
        "PUT",
        progress,
        &signed,
        Some(place(&f.saga, "2", 0.5)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["document"], f.saga.as_str());
    // KOReader's page 2 is the reader app's second page.
    let kept: (String, f64, Option<String>) = sqlx::query_as(
        "SELECT href, total_progression, device FROM book_progress WHERE edition_id = 1",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(kept, ("p001.jpg".to_owned(), 0.5, Some("Kobo".to_owned())));
    let uri = format!("{progress}/{}", f.saga.to_ascii_uppercase());
    let (_, body) = send(&f.app, "GET", &uri, &signed, None).await;
    assert_eq!(
        (body["progress"].as_str(), body["device_id"].as_str()),
        (Some("2"), Some("K1"))
    );
    // The reader app went on to the third page later: that's answered, as a page from 1.
    sqlx::query("UPDATE book_progress SET href = 'p002.jpg', updated_at = updated_at + 5000")
        .execute(&f.pool)
        .await
        .unwrap();
    let (_, body) = send(&f.app, "GET", &uri, &signed, None).await;
    assert_eq!(
        (body["progress"].as_str(), body["device_id"].as_str()),
        (Some("3"), Some("Melete"))
    );
    // A page the comic hasn't leaves the reader app's place alone.
    send(
        &f.app,
        "PUT",
        progress,
        &signed,
        Some(place(&f.saga, "9", 0.9)),
    )
    .await;
    let href: String = sqlx::query_scalar("SELECT href FROM book_progress WHERE edition_id = 1")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(href, "p002.jpg");
}

#[tokio::test]
async fn a_key_sees_only_what_its_person_may_see() {
    let f = fixture().await;
    let signed = koreader("alice", &f.key);
    let progress = "/api/v1/koreader/syncs/progress";
    // Dune is in a library alice may not see: KOReader's place is kept as hers, and nothing of
    // the edition is touched or told.
    let (status, _) = send(
        &f.app,
        "PUT",
        progress,
        &signed,
        Some(place(&f.dune, "/body/DocFragment[3]", 0.2)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let places: i64 = sqlx::query_scalar("SELECT count(*) FROM book_progress")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(places, 0);
    // Another person's place in Dune, newer, isn't answered to her.
    let bob = testing::user(&f.pool, "bob", false).await;
    sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES (?, 2, 'chapters/c003.json', 0, 0.9, 9999999999999)",
    )
    .bind(bob.id)
    .execute(&f.pool)
    .await
    .unwrap();
    let (_, body) = send(
        &f.app,
        "GET",
        &format!("{progress}/{}", f.dune),
        &signed,
        None,
    )
    .await;
    assert_eq!(body["progress"], "/body/DocFragment[3]");
    assert_eq!(body["percentage"], 0.2);
    // Nothing kept for a document is an empty answer, as KOReader expects.
    let none = "0123456789abcdef0123456789abcdef";
    let (status, body) = send(&f.app, "GET", &format!("{progress}/{none}"), &signed, None).await;
    assert_eq!((status, body), (StatusCode::OK, json!({})));
}

#[tokio::test]
async fn a_place_that_isnt_one_is_refused() {
    let f = fixture().await;
    let signed = koreader("alice", &f.key);
    let progress = "/api/v1/koreader/syncs/progress";
    for bad in [
        place("not-a-document", "2", 0.5),
        place(&f.saga, "", 0.5),
        place(&f.saga, "2", 1.5),
        place(&f.saga, &"x".repeat(501), 0.5),
    ] {
        let (status, _) = send(&f.app, "PUT", progress, &signed, Some(bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn a_synced_place_is_a_sitting_only_in_what_the_person_may_see() {
    let f = fixture().await;
    let signed = koreader("alice", &f.key);
    for place in [
        place(&f.saga, "2", 0.5),
        place(&f.dune, "/body/DocFragment[3]", 0.2),
    ] {
        let uri = "/api/v1/koreader/syncs/progress";
        let (status, _) = send(&f.app, "PUT", uri, &signed, Some(place)).await;
        assert_eq!(status, StatusCode::OK);
    }
    let sittings: Vec<(i64, String, f64)> =
        sqlx::query_as("SELECT edition_id, device, furthest FROM reading_history")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(sittings, [(1, "K1".to_owned(), 0.5)]);
}
