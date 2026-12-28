//! A comic page's panels: placed on the page at its own size, in the order it reads.

use super::*;

/// A page of 2,400 by 3,600 with two panels above and one below, as a JPEG.
fn three_panels() -> Vec<u8> {
    let mut page = image::GrayImage::from_pixel(2400, 3600, image::Luma([255]));
    for (left, top, right, bottom) in [
        (100, 100, 1180, 1780),
        (1220, 100, 2300, 1780),
        (100, 1820, 2300, 3500),
    ] {
        for y in top..bottom {
            for x in left..right {
                page.put_pixel(x, y, image::Luma([30]));
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    page.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn a_pages_panels_are_placed_on_it_in_the_order_it_reads() {
    let (app, token, pool, library, cache) = comics().await;
    crate::books::archive::testing::zip(
        &library.path().join("v01.cbz"),
        &[("a/1.jpg", &three_panels()), ("b/2.jpg", &jpeg(800, 600))],
    );
    sqlx::query(
        "UPDATE book_pages SET width = 2400, height = 3600 WHERE edition_id = 1 AND number = 0",
    )
    .execute(&pool)
    .await
    .unwrap();
    let uri = "/api/v1/books/editions/1/panels/p000.json";
    let places = |body: &serde_json::Value| -> Vec<[i64; 4]> {
        body["panels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| ["x", "y", "width", "height"].map(|k| p[k].as_i64().unwrap()))
            .collect()
    };
    let near = |found: &[[i64; 4]], expected: &[[i64; 4]]| {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (f, e) in found.iter().zip(expected) {
            // The page is drawn at half its size, so an edge may be a pixel or two out.
            assert!(
                f.iter().zip(e).all(|(a, b)| (a - b).abs() <= 6),
                "{found:?}"
            );
        }
    };
    let (left, right, below) = (
        [100, 100, 1080, 1680],
        [1220, 100, 1080, 1680],
        [100, 1820, 2200, 1680],
    );
    // A manga library reads right to left.
    let (status, body) = get(&app, &token, uri).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["width"], &body["height"]),
        (&json!(2400), &json!(3600))
    );
    near(&places(&body), &[right, left, below]);
    // The page as the apps get it is all that was drawn.
    assert_eq!(walkdir(cache.path()), 1);
    fetch(&app, &token, "/api/v1/books/editions/1/p000.jpg").await;
    assert_eq!(walkdir(cache.path()), 1);
    // A file that says it reads left to right does.
    sqlx::query("UPDATE book_editions SET reading_direction = 'ltr' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    near(
        &places(&get(&app, &token, uri).await.1),
        &[left, right, below],
    );
}

#[tokio::test]
async fn a_page_with_no_panels_is_read_whole_and_a_strip_isnt_drawn_for_them() {
    let (app, token, _, _library, cache) = comics().await;
    let (status, body) = get(&app, &token, "/api/v1/books/editions/1/panels/p001.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"width": 800, "height": 600, "panels": []}));
    let drawn = walkdir(cache.path());
    let (status, body) = get(&app, &token, "/api/v1/books/editions/2/panels/p000.json").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"width": 200, "height": 900, "panels": []}));
    assert_eq!(walkdir(cache.path()), drawn);
    for uri in [
        "/api/v1/books/editions/1/panels/p002.json",
        "/api/v1/books/editions/1/panels/p0001.json",
        "/api/v1/books/editions/1/panels/p000.jpg",
        "/api/v1/books/editions/9/panels/p000.json",
    ] {
        assert_eq!(
            fetch(&app, &token, uri).await.0,
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
}
