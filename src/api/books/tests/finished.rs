//! Marking books read by hand: a place at the end, never a sitting.

use super::progress::send;
use super::text::book;
use super::*;

const READ: &str = "/api/v1/books/read";

#[tokio::test]
async fn a_book_marked_read_is_at_its_end_and_marked_unread_at_its_start() {
    let (app, token, pool, ..) = book().await;
    let history = async || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM reading_history")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let place = "/api/v1/books/editions/1/progress";
    // Read partway on a device whose clock is a little ahead.
    let ahead = (crate::db::unix_now() + 30) * 1000;
    let there = json!({"href": "chapters/c000.json", "progression": 0.5, "totalProgression": 0.3,
                       "updated": ahead, "device": "Living room iPad"});
    send(&app, &token, "PUT", place, there).await;
    let before = history().await;

    let mark = json!({"editions": ["1"], "read": true});
    let (status, places) = send(&app, &token, "PUT", READ, mark).await;
    assert_eq!(status, StatusCode::OK, "{places}");
    assert_eq!(places[0]["edition"], "1");
    assert_eq!(places[0]["href"], "chapters/c001.json");
    assert_eq!(places[0]["totalProgression"], 1.0);
    assert!(places[0]["updated"].as_i64().unwrap() > ahead);
    let (_, kept) = get(&app, &token, place).await;
    assert_eq!(kept["totalProgression"], 1.0);

    let unread = json!({"editions": ["1"], "read": false});
    let (_, places) = send(&app, &token, "PUT", READ, unread).await;
    assert_eq!(places[0]["href"], "chapters/c000.json");
    assert_eq!(places[0]["totalProgression"], 0.0);
    assert_eq!(history().await, before, "marking isn't reading");
}

#[tokio::test]
async fn a_whole_series_is_marked_at_once_or_not_at_all() {
    let (pool, app, token) = setup().await;
    let both = json!({"editions": ["3", "4", "3"], "read": true});
    let (status, places) = send(&app, &token, "PUT", READ, both).await;
    assert_eq!(status, StatusCode::OK, "{places}");
    let mut marked: Vec<_> = places.as_array().unwrap().iter().collect();
    marked.sort_by_key(|p| p["edition"].as_str().map(str::to_owned));
    let hrefs: Vec<_> = marked.iter().map(|p| p["href"].clone()).collect();
    assert_eq!(hrefs, ["p000.jpg", "p000.jpg"], "their only pages");

    // One that's missing, protected, not there or not theirs: nothing is marked.
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    for other in ["10", "6", "99", "x"] {
        let body = json!({"editions": ["1", other], "read": true});
        let (status, _) = send(&app, &token, "PUT", READ, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{other}");
    }
    let marked: i64 = sqlx::query_scalar("SELECT count(*) FROM book_progress WHERE user_id = ?")
        .bind(reader)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(marked, 2);
    for wrong in [
        json!({"editions": [], "read": true}),
        json!({"editions": vec!["1"; 1].into_iter().chain((0..501).map(|_| "2")).collect::<Vec<_>>(),
               "read": true, "extra": 1}),
        json!({"editions": ["1"]}),
    ] {
        let (status, _) = send(&app, &token, "PUT", READ, wrong).await;
        assert!(status.is_client_error(), "{status}");
    }
}
