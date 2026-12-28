//! How fast someone reads, learned from their own sittings, and the time left.

use super::*;

/// Sittings of user `reader` with edition `edition`: minutes, from, to.
async fn read(pool: &sqlx::SqlitePool, edition: i64, sittings: &[(f64, f64, f64)]) {
    for (minutes, from, to) in sittings {
        sqlx::query(
            "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at,
                 last_at, read_ms, from_progression, progression, furthest)
             SELECT u.id, e.id, e.work_id, '', 0, 0, CAST(?2 * 60000 AS INTEGER), ?3, ?4, ?4
             FROM book_editions e, users u WHERE e.id = ?1 AND u.username = 'reader'",
        )
        .bind(edition)
        .bind(minutes)
        .bind(from)
        .bind(to)
        .execute(pool)
        .await
        .unwrap();
    }
}

/// Two books of 10,000 words (1, 2) and a PDF of 100 pages (5) in the books library, a
/// manga of 200 pages (3), a comic of 100 (4) and an audiobook (6).
async fn shelf() -> (axum::Router, String, sqlx::SqlitePool, tempfile::TempDir) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'books', 'books', '/b', NULL), (2, 'manga', 'comics', '/m', 'manga'),
             (3, 'comics', 'comics', '/c', NULL), (4, 'audiobooks', 'audiobooks', '/a', NULL);
         INSERT INTO book_works (id, key, title) VALUES (1, 'w', 'A Work');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, pages) VALUES
             (1, 1, 'a', 'epub', 1, 1, 1, 1, 1, 1, 'A', NULL),
             (2, 1, 'b', 'epub', 1, 1, 1, 1, 1, 1, 'B', NULL),
             (3, 2, 'c', 'cbz', 1, 1, 1, 1, 1, 1, 'C', 200),
             (4, 3, 'd', 'cbz', 1, 1, 1, 1, 1, 1, 'D', 100),
             (5, 1, 'e', 'pdf', 1, 1, 1, 1, 1, 1, 'E', 100),
             (6, 4, 'f', 'm4b', 1, 1, 1, 1, 1, 1, 'F', NULL);
         INSERT INTO book_chapters (edition_id, number, title, parts, words, images) VALUES
             (1, 0, 'One', '[\"a\"]', 4000, 0), (1, 1, 'Two', '[\"b\"]', 6000, 0),
             (2, 0, 'One', '[\"a\"]', 10000, 0);
         WITH RECURSIVE n (at) AS (VALUES (0) UNION ALL SELECT at + 1 FROM n WHERE at < 199)
         INSERT INTO book_pages (edition_id, number, name, width, height)
         SELECT e.id, at, at, 10, 15 FROM n JOIN book_editions e ON at < e.pages;",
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
    (app, token, pool, cache)
}

fn uri(edition: i64) -> String {
    format!("/api/v1/books/editions/{edition}/pace")
}

#[tokio::test]
async fn a_speed_is_learned_from_this_book_or_others_of_its_kind() {
    let (app, token, pool, _cache) = shelf().await;
    // Nothing read: no guess.
    let (status, body) = get(&app, &token, &uri(1)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"unit": "words", "total": 10000, "read": 0, "perMinute": null,
               "learnedFrom": null, "minutesLeft": null})
    );
    // Nine minutes isn't enough; a tenth, elsewhere, is, for both.
    read(&pool, 2, &[(9.0, 0.0, 0.18)]).await;
    assert_eq!(get(&app, &token, &uri(2)).await.1["perMinute"], json!(null));
    read(&pool, 1, &[(1.0, 0.0, 0.02)]).await;
    let (_, body) = get(&app, &token, &uri(1)).await;
    assert_eq!(
        (
            &body["perMinute"],
            &body["learnedFrom"],
            &body["minutesLeft"]
        ),
        (&json!(200.0), &json!("others"), &json!(50))
    );
    // Then the book's own, from where they are in it.
    read(&pool, 1, &[(10.0, 0.02, 0.12)]).await;
    sqlx::query(
        "INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) SELECT id, 1, 'chapters/c000.json', 0.5, 0.5, 1 FROM users",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, body) = get(&app, &token, &uri(1)).await;
    assert_eq!(
        body,
        json!({"unit": "words", "total": 10000, "read": 5000, "perMinute": 109.1,
               "learnedFrom": "this", "minutesLeft": 46})
    );
}

#[tokio::test]
async fn kinds_are_apart_and_only_reading_counts() {
    let (app, token, pool, _cache) = shelf().await;
    // 100 pages of manga in 20 minutes; a comic's and a PDF's pages are read otherwise.
    read(&pool, 3, &[(20.0, 0.0, 0.5)]).await;
    let (_, body) = get(&app, &token, &uri(3)).await;
    assert_eq!(
        (&body["unit"], &body["perMinute"], &body["minutesLeft"]),
        (&json!("pages"), &json!(5.0), &json!(40))
    );
    for other in [1, 4, 5] {
        assert_eq!(
            get(&app, &token, &uri(other)).await.1["perMinute"],
            json!(null)
        );
    }
    // Leafing to the end, a look of half a minute, turning back and a comic left open.
    read(
        &pool,
        3,
        &[
            (2.0, 0.5, 1.0),
            (0.5, 0.0, 0.01),
            (5.0, 0.5, 0.5),
            (300.0, 0.5, 0.51),
        ],
    )
    .await;
    assert_eq!(get(&app, &token, &uri(3)).await.1["perMinute"], json!(5.0));
    // An audiobook's length is known; what isn't there isn't.
    for none in [6, 9] {
        assert_eq!(get(&app, &token, &uri(none)).await.0, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn someone_elses_reading_teaches_nothing_and_hidden_books_answer_nothing() {
    let (app, _, pool, _cache) = shelf().await;
    read(&pool, 1, &[(30.0, 0.0, 0.6)]).await;
    let other = crate::auth::testing::user(&pool, "alice", false).await;
    let (_, token) =
        crate::auth::issue_token(&pool, other.id, crate::auth::TokenKind::Session, "t")
            .await
            .unwrap();
    assert_eq!(get(&app, &token, &uri(1)).await.1["perMinute"], json!(null));
    let restriction = Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    set_restriction(&pool, other.id, Some(&restriction))
        .await
        .unwrap();
    assert_eq!(get(&app, &token, &uri(1)).await.0, StatusCode::NOT_FOUND);
}
