//! A book's illustrations by where they fall.

use super::text::{book, changed, write};
use super::*;

const URI: &str = "/api/v1/books/editions/1/illustrations";

/// The places a second chapter holding `body` gives its pictures, as (block, place, width).
async fn second_chapter(body: &str) -> Vec<(i64, String, i64)> {
    let (app, token, pool, library, _cache) = book().await;
    let c2 = format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>{body}</body></html>"#);
    write(
        &library.path().join("Dune.epub"),
        &changed("OEBPS/text/c2.xhtml", Some(c2.into_bytes()), ""),
    );
    // As a scan after the change would count them.
    sqlx::query("UPDATE book_chapters SET images = 1")
        .execute(&pool)
        .await
        .unwrap();
    let (status, answer) = get(&app, &token, URI).await;
    assert_eq!(status, StatusCode::OK);
    answer["illustrations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["href"] == "chapters/c001.json")
        .map(|p| {
            (
                p["block"].as_i64().unwrap(),
                p["place"].as_str().unwrap().to_owned(),
                p["w"].as_i64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_books_pictures_are_told_by_where_they_fall() {
    let (app, token, _pool, _library, _cache) = book().await;
    let (status, answer) = get(&app, &token, URI).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        answer,
        json!({"illustrations": [
            {"href": "chapters/c000.json", "block": 2, "place": "within",
             "src": "images/i000.jpg", "w": 1400, "h": 700}
        ]})
    );
    const COVER: &str = r#"<img src="../images/cover.jpg"/>"#;
    let at = |block, place: &str| (block, place.to_owned(), 300);
    // The number of the block is the chapter's own, headings and breaks counted.
    assert_eq!(
        second_chapter(&format!("<h1>Two</h1>{COVER}<p>Fear.</p><hr/>{COVER}")).await,
        [at(1, "opening"), at(4, "closing")]
    );
    assert_eq!(second_chapter(COVER).await, [at(0, "opening")]);
}

#[tokio::test]
async fn ornaments_are_not_illustrations() {
    // Used three times, a picture is part of the page's design.
    const COVER: &str = r#"<img src="../images/cover.jpg"/>"#;
    assert_eq!(
        second_chapter(&format!("{COVER}<p>One.</p>{COVER}<p>Two.</p>{COVER}")).await,
        []
    );
    // Small or thin ones are too.
    for (width, height) in [(299, 500), (900, 300), (300, 900), (64, 64)] {
        let (app, token, _pool, library, _cache) = book().await;
        write(
            &library.path().join("Dune.epub"),
            &changed("OEBPS/images/map.jpg", Some(jpeg(width, height)), ""),
        );
        let (_, answer) = get(&app, &token, URI).await;
        assert_eq!(answer["illustrations"], json!([]), "{width}×{height}");
    }
}

#[tokio::test]
async fn illustrations_are_only_for_who_may_read_the_book() {
    let (app, token, pool, library, _cache) = book().await;
    let (status, _) = get(&app, &token, "/api/v1/books/editions/99/illustrations").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A book that became copy protected isn't opened.
    write(
        &library.path().join("Dune.epub"),
        &super::text::files(&[("META-INF/rights.xml", b"<rights/>")]),
    );
    assert_eq!(get(&app, &token, URI).await.0, StatusCode::NOT_FOUND);
    write(&library.path().join("Dune.epub"), &super::text::files(&[]));
    assert_eq!(get(&app, &token, URI).await.0, StatusCode::OK);
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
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
    assert_eq!(get(&app, &token, URI).await.0, StatusCode::NOT_FOUND);
}
