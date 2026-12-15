//! Audiobooks: their manifest, their parts served with ranges and through stream links, places
//! kept in them, and none of it for someone who may not hear them.

use super::*;

/// An audiobooks library (2) holding Dune as an M4B with two chapters, scanned, and a books
/// library (1) holding its EPUB as the same work; a reader's session.
async fn audiobook() -> (
    axum::Router,
    String,
    sqlx::SqlitePool,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let library = tempfile::tempdir().unwrap();
    let dune = library.path().join("Frank Herbert/Dune/Dune.m4b");
    std::fs::create_dir_all(dune.parent().unwrap()).unwrap();
    let meta = library.path().join("meta.txt");
    std::fs::write(
        &meta,
        ";FFMETADATA1\nalbum=Dune\nartist=Frank Herbert\ncomposer=Simon Vance\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Book One\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Book Two\n",
    )
    .unwrap();
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=d=2",
            "-i",
        ])
        .arg(&meta)
        .args(["-map", "0:a", "-map_metadata", "1", "-map_chapters", "1"])
        .arg(&dune)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::remove_file(meta).unwrap();
    let pool = crate::db::open_in_memory().await;
    let configs = [
        ("books", crate::library::LibraryKind::Books),
        ("listen", crate::library::LibraryKind::Audiobooks),
    ]
    .map(|(name, kind)| crate::library::LibraryConfig {
        name: name.into(),
        kind,
        path: library.path().to_path_buf(),
    });
    let libraries = crate::library::sync_config(&pool, &configs).await.unwrap();
    crate::library::books::scan(&pool, &libraries[1])
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             SELECT 9, 1, 'Dune.epub', 'epub', 1, 1, 1, 1, 1, work_id, 'Dune'
             FROM book_editions WHERE id = 1;
         INSERT INTO book_chapters (edition_id, number, title, parts, words, images)
             VALUES (9, 0, 'One', '[\"a.xhtml\"]', 3, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let cache = tempfile::tempdir().unwrap();
    let app = super::super::routes(pool.clone(), cache.path().to_path_buf(), "ffmpeg".into());
    (app, token, pool, library, cache)
}

async fn fetch(
    app: &axum::Router,
    token: Option<&str>,
    method: &str,
    uri: &str,
    range: Option<&str>,
) -> axum::response::Response {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if let Some(range) = range {
        request = request.header("range", range);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn json_of(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn an_audiobooks_manifest_lists_its_parts_and_chapters_and_its_ebook() {
    let (app, token, ..) = audiobook().await;
    let (status, manifest) = get(&app, &token, "/api/v1/books/editions/1/manifest.json").await;
    assert_eq!(status, StatusCode::OK);
    let metadata = &manifest["metadata"];
    assert_eq!(metadata["@type"], "http://schema.org/Audiobook");
    assert_eq!(
        (
            &metadata["title"],
            &metadata["author"],
            &metadata["narrators"]
        ),
        (
            &json!("Dune"),
            &json!("Frank Herbert"),
            &json!(["Simon Vance"])
        )
    );
    assert!((metadata["duration"].as_f64().unwrap() - 2.0).abs() < 0.2);
    assert_eq!(manifest["readingOrder"][0]["href"], "audio/a000.m4b");
    assert_eq!(manifest["readingOrder"][0]["type"], "audio/mp4");
    let toc: Vec<(&str, &str)> = manifest["toc"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["href"].as_str().unwrap(), c["title"].as_str().unwrap()))
        .collect();
    assert_eq!(
        toc,
        [
            ("audio/a000.m4b#t=0", "Book One"),
            ("audio/a000.m4b#t=1", "Book Two")
        ]
    );
    assert_eq!(
        manifest["links"][1],
        json!({"rel": "alternate", "href": "../9/manifest.json", "type": "application/webpub+json"})
    );
    // And the ebook names its audiobook.
    let (_, ebook) = get(&app, &token, "/api/v1/books/editions/9/manifest.json").await;
    assert_eq!(
        ebook["links"][1],
        json!({"rel": "alternate", "href": "../1/manifest.json", "type": "application/audiobook+json"})
    );
    // Not in the reader app's library until it plays audiobooks.
    let (_, library) = get(&app, &token, "/api/v1/books/library").await;
    let ids: Vec<&str> = library
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["9"]);
}

#[tokio::test]
async fn parts_are_served_as_they_are_with_ranges_and_through_links() {
    let (app, token, _pool, _library, _cache) = audiobook().await;
    let part = "/api/v1/books/editions/1/audio/a000.m4b";
    let response = fetch(&app, Some(&token), "GET", part, Some("bytes=0-9")).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-type"], "audio/mp4");
    for wrong in ["a0000.m4b", "a000.mp3", "a001.m4b", "../Dune.m4b"] {
        let uri = format!("/api/v1/books/editions/1/audio/{wrong}");
        let response = fetch(&app, Some(&token), "GET", &uri, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{wrong}");
    }
    assert_eq!(
        fetch(&app, None, "GET", part, None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let play = format!("{part}/play");
    let response = fetch(&app, Some(&token), "POST", &play, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let link = json_of(response).await;
    let mut keys: Vec<&String> = link.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "content_type",
            "duration_seconds",
            "expires_at",
            "stream_url"
        ]
    );
    assert_eq!(link["content_type"], "audio/mp4");
    let url = link["stream_url"].as_str().unwrap();
    assert!(url.starts_with("/api/v1/books/stream/mls_"), "{url}");
    let response = fetch(&app, None, "GET", url, Some("bytes=0-3")).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let unknown = "/api/v1/books/stream/mls_made-up";
    assert_eq!(
        fetch(&app, None, "GET", unknown, None).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn nothing_is_heard_by_someone_who_may_not_see_it() {
    // The library stays, so only access refuses.
    let (app, token, pool, _library, _cache) = audiobook().await;
    let play = "/api/v1/books/editions/1/audio/a000.m4b/play";
    let link = json_of(fetch(&app, Some(&token), "POST", play, None).await).await;
    let url = link["stream_url"].as_str().unwrap().to_owned();
    let response = fetch(&app, None, "GET", &url, Some("bytes=0-3")).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    // An audiobook's file gives no age rating, so an age limit hides it.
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
    for (method, uri) in [
        ("GET", "/api/v1/books/editions/1/manifest.json"),
        ("GET", "/api/v1/books/editions/1/audio/a000.m4b"),
        ("POST", play),
        ("GET", url.as_str()),
    ] {
        let response = fetch(&app, Some(&token), method, uri, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn a_place_in_an_audiobook_is_a_time_in_one_of_its_parts() {
    let (app, token, ..) = audiobook().await;
    let put = |href: &'static str| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let request = Request::put("/api/v1/books/editions/1/progress")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"href": href, "progression": 0.5, "totalProgression": 0.5}).to_string(),
                ))
                .unwrap();
            app.oneshot(request).await.unwrap().status()
        }
    };
    assert_eq!(put("audio/a000.m4b").await, StatusCode::OK);
    assert_eq!(put("audio/a001.m4b").await, StatusCode::BAD_REQUEST);
    assert_eq!(put("p000.jpg").await, StatusCode::BAD_REQUEST);
    let (_, places) = get(&app, &token, "/api/v1/books/progress").await;
    assert_eq!(places[0]["edition"], "1");
    assert_eq!(places[0]["href"], "audio/a000.m4b");
}

/// A player may hold a link to every part of a long audiobook, and asking again and again, or
/// for book after book, still keeps the links a session holds bounded.
#[tokio::test]
async fn a_long_audiobook_keeps_a_link_to_every_part() {
    let (app, token, pool, _library, _cache) = audiobook().await;
    // Edition 1 in 120 parts, and three more audiobooks of one part each.
    sqlx::raw_sql(
        "WITH RECURSIVE n (x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 119)
         INSERT INTO book_audio_parts (edition_id, number, name, size, duration_seconds)
             SELECT 1, x, 'p' || x || '.m4b', 1, 1 FROM n;
         WITH RECURSIVE n (x) AS (SELECT 2 UNION ALL SELECT x + 1 FROM n WHERE x < 4)
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title,
                 duration_seconds)
             SELECT x, library_id, x || rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title,
                 duration_seconds
             FROM book_editions, n WHERE id = 1;
         INSERT INTO book_audio_parts (edition_id, number, name, size, duration_seconds)
             SELECT id, 0, '', 1, 1 FROM book_editions WHERE id BETWEEN 2 AND 4;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let play = |id: i64, number: usize| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let uri = format!("/api/v1/books/editions/{id}/audio/a{number:03}.m4b/play");
            let response = fetch(&app, Some(&token), "POST", &uri, None).await;
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            json_of(response).await["stream_url"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let links = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM book_streams WHERE edition_id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };

    let first = play(1, 0).await;
    for number in 1..120 {
        play(1, number).await;
    }
    let response = fetch(&app, None, "GET", &first, Some("bytes=0-3")).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(links(1).await, 120);
    // Asking again: a link for every part and 50 more, the oldest dropped.
    for _ in 0..100 {
        play(1, 7).await;
    }
    assert_eq!(links(1).await, 170);
    let response = fetch(&app, None, "GET", &first, None).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    // The latest three audiobooks keep theirs; the fourth's go.
    for id in 2..5 {
        play(id, 0).await;
    }
    let kept: Vec<i64> = [
        links(1).await,
        links(2).await,
        links(3).await,
        links(4).await,
    ]
    .into();
    assert_eq!(kept, [0, 1, 1, 1]);
}
