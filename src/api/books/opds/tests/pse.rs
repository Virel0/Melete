//! OPDS-PSE: a comic's pages one at a time in the 1.2 catalogues, with the last page read.

use axum::http::{StatusCode, header};

use super::{fixture, send};

const COMICS: &str = "/api/v1/books/opds/v1.2/publications.xml?kind=comics";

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

/// Saga's CBZ with three pages of known size, bob on its second; the folder of images with two,
/// the first on disk.
async fn paged(f: &super::Fixture) {
    std::fs::write(f._dir.path().join("comics/Folder/1.jpg"), jpeg(800, 1200)).unwrap();
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'bob'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO book_pages (edition_id, number, name, width, height) VALUES
             (5, 0, 'a.jpg', 10, 15), (5, 1, 'b.jpg', 10, 15), (5, 2, 'c.jpg', 10, 15),
             (6, 0, '1.jpg', 800, 1200), (6, 1, '2.jpg', 800, 1200);
         INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES ({bob}, 5, 'p001.jpg', 0, 0.5, 1766102400000);"
    )))
    .execute(&f.pool)
    .await
    .unwrap();
}

/// The entry titled `title` in `feed`.
fn entry<'a>(feed: &'a str, title: &str) -> &'a str {
    let start = feed
        .find(&format!("<title>{title}</title>"))
        .unwrap_or_else(|| panic!("no {title} in {feed}"));
    let entry = &feed[start..];
    &entry[..entry.find("</entry>").unwrap()]
}

async fn text(f: &super::Fixture, uri: &str, signed: &[(&'static str, String)]) -> String {
    let (status, _, body) = send(&f.app, uri, signed, &[]).await;
    assert_eq!(status, StatusCode::OK, "{uri}");
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn a_comics_pages_stream_with_the_last_one_read() {
    let f = fixture().await;
    paged(&f).await;
    let bob = text(&f, COMICS, &f.bob).await;
    assert!(bob.contains(r#"xmlns:pse="http://vaemendis.net/opds-pse/ns""#));
    let saga = entry(&bob, "Saga v01");
    assert!(
        saga.contains(
            r#"<link rel="http://vaemendis.net/opds-pse/stream" type="image/jpeg" href="../editions/5/pages/{pageNumber}?width={maxWidth}" pse:count="3" pse:lastRead="2" pse:lastReadDate="2025-12-19T00:00:00Z"/>"#
        ),
        "{saga}"
    );
    assert!(saga.contains("opds-spec.org/acquisition"));
    // A folder of images has no file to download, only its pages.
    let folder = entry(&bob, "Folder");
    assert!(
        folder.contains(
            r#"href="../editions/6/pages/{pageNumber}?width={maxWidth}" pse:count="2"/>"#
        ),
        "{folder}"
    );
    assert!(!folder.contains("opds-spec.org/acquisition"), "{folder}");
    // Pages not yet known aren't offered.
    assert!(!entry(&bob, "100% Manga").contains("opds-pse"));
    // Another person's place isn't theirs.
    let alice = text(&f, COMICS, &f.alice).await;
    assert!(!entry(&alice, "Saga v01").contains("lastRead"));
    // The 2.0 catalogue streams no pages, so it doesn't list the folder.
    let v2 = text(
        &f,
        "/api/v1/books/opds/v2/publications.json?kind=comics",
        &f.bob,
    )
    .await;
    assert!(!v2.contains("\"Folder\""), "{v2}");
}

#[tokio::test]
async fn a_folder_is_listed_only_once_every_page_has_its_size() {
    let f = fixture().await;
    paged(&f).await;
    sqlx::query("UPDATE book_pages SET width = NULL WHERE edition_id = 6 AND number = 1")
        .execute(&f.pool)
        .await
        .unwrap();
    let bob = text(&f, COMICS, &f.bob).await;
    assert!(!bob.contains("<title>Folder</title>"), "{bob}");
}

#[tokio::test]
async fn a_streamed_page_is_drawn_to_the_width_asked_for_whoever_may_see_it() {
    let f = fixture().await;
    paged(&f).await;
    let page = "/api/v1/books/opds/editions/6/pages/0";
    let (status, headers, body) = send(&f.app, &format!("{page}?width=400"), &f.bob, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    let size = imagesize::blob_size(&body).unwrap();
    assert_eq!((size.width, size.height), (400, 600));
    let (status, _, body) = send(&f.app, page, &f.alice, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.is_empty());
    let refused = [
        (
            "/api/v1/books/opds/editions/6/pages/2",
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/books/opds/editions/1/pages/0",
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/books/opds/editions/6/pages/first",
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (uri, expected) in refused {
        let (status, _, _) = send(&f.app, uri, &f.bob, &[]).await;
        assert_eq!(status, expected, "{uri}");
    }
    let (status, _, _) = send(&f.app, page, &[], &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
