//! A PDF's pages, drawn by Melete itself in a process of its own.

use super::*;
use crate::books::pdf::testing::{pdf, renderer};

/// A comics library holding a PDF of two pages, and a books library holding another, as a scan
/// saw them; the routes, a token, the pool and the folders.
async fn pdfs() -> (
    axum::Router,
    String,
    sqlx::SqlitePool,
    tempfile::TempDir,
    tempfile::TempDir,
) {
    let library = tempfile::tempdir().unwrap();
    std::fs::write(
        library.path().join("v01.pdf"),
        pdf(&[(600, 800), (800, 600)]),
    )
    .unwrap();
    std::fs::write(library.path().join("book.pdf"), pdf(&[(600, 800)])).unwrap();
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'comics', 'comics', '{0}'),
             (2, 'books', 'books', '{0}');
         INSERT INTO book_works (id, key, title) VALUES (1, 'w1', 'A Comic'), (2, 'w2', 'A Book');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, pages,
             age_rating, cover) VALUES
             (1, 1, 'v01.pdf', 'pdf', 1, 1, 1, 1, 1, 1, 'A Comic', 2, 0, '0'),
             (2, 2, 'book.pdf', 'pdf', 1, 1, 1, 1, 1, 2, 'A Book', 1, 0, '0');
         INSERT INTO book_pages (edition_id, number, name, double, width, height) VALUES
             (1, 0, '0', 0, 600, 800), (1, 1, '1', 1, 800, 600), (2, 0, '0', 0, 600, 800);",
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
    let app = super::super::routes_with(
        pool.clone(),
        cache.path().to_path_buf(),
        "ffmpeg".into(),
        Some(renderer()),
    );
    (app, token, pool, library, cache)
}

#[tokio::test]
async fn a_pdfs_pages_are_drawn_to_the_size_asked() {
    let (app, token, _pool, _library, _cache) = pdfs().await;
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
    // Drawn larger than its size in points when the screen is: a PDF has no pixels of its own.
    assert_eq!(
        page("/api/v1/books/editions/1/p000.jpg").await,
        (1350, 1800)
    );
    assert_eq!(
        page("/api/v1/books/editions/1/p001.jpg?width=400").await,
        (400, 300)
    );
    assert_eq!(page("/api/v1/books/editions/1/cover.jpg").await, (600, 800));
    // A book's PDF too, though the library doesn't list it yet.
    assert_eq!(
        page("/api/v1/books/editions/2/p000.jpg").await,
        (1350, 1800)
    );
    let (_, library) = get(&app, &token, "/api/v1/books/library").await;
    let listed: Vec<_> = library
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["id"].as_str().unwrap(), e["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(listed, [("1", "manga")]);
    let (status, manifest) = get(&app, &token, "/api/v1/books/editions/2/manifest.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(manifest["readingOrder"][0]["width"], 600);
}

#[tokio::test]
async fn a_page_a_pdf_cant_draw_is_noted_and_not_tried_again() {
    let (app, token, pool, library, cache) = pdfs().await;
    std::fs::write(library.path().join("v01.pdf"), b"%PDF-1.7 broken").unwrap();
    for _ in 0..2 {
        let (status, ..) = fetch(&app, &token, "/api/v1/books/editions/1/p000.jpg").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        walkdir(cache.path()),
        1,
        "only the note that it can't be drawn"
    );
    // Without a PDF reader, no page is drawn.
    let elsewhere = tempfile::tempdir().unwrap();
    let app = super::super::routes_with(pool, elsewhere.path().into(), "ffmpeg".into(), None);
    let (status, ..) = fetch(&app, &token, "/api/v1/books/editions/2/p000.jpg").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
