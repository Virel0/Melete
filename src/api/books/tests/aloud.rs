//! Reading along with a book's recording, as the apps are told of it.

use std::sync::Arc;

use super::*;
use crate::books::read_along::testing::{Tones, run, shelf};

const URI: &str = "/api/v1/books/editions/1/read-along";

/// The shelf's routes and a reader's token, before anything is heard.
async fn reader(root: &std::path::Path) -> (axum::Router, String, sqlx::SqlitePool, Vec<f64>) {
    let (pool, starts) = shelf(root).await;
    let user = crate::auth::testing::user(&pool, "reader", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let app = super::super::routes(pool.clone(), root.join("cache"), "ffmpeg".into());
    (app, token, pool, starts)
}

#[tokio::test]
async fn an_app_is_told_when_each_sentence_is_read() {
    let root = tempfile::tempdir().unwrap();
    let (app, token, pool, starts) = reader(root.path()).await;
    let (status, before) = get(&app, &token, URI).await;
    assert_eq!(status, StatusCode::OK);
    let waits = if crate::local_ai::BUILT {
        "waiting"
    } else {
        "off"
    };
    assert_eq!(
        before["audiobooks"],
        json!([{"id": "2", "state": waits, "heard": 0.0, "sentences": 0, "timed": 0, "chapters": []}])
    );
    let first = format!("{URI}/2/c000.json");
    assert_eq!(get(&app, &token, &first).await.0, StatusCode::NOT_FOUND);

    run(&pool, &Arc::new(Tones::default())).await;
    let (_, after) = get(&app, &token, URI).await;
    let book = &after["audiobooks"][0];
    assert_eq!(
        (
            &book["state"],
            &book["heard"],
            &book["sentences"],
            &book["timed"]
        ),
        (&json!("ready"), &json!(1.0), &json!(8), &json!(6))
    );
    let chapters = book["chapters"].as_array().unwrap();
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[1]["href"], "chapters/c001.json");
    assert_eq!(chapters[1]["audio"], "audio/a001.wav");
    assert!((chapters[1]["from"].as_f64().unwrap() - starts[3]).abs() < 0.05);

    let (status, chapter) = get(&app, &token, &first).await;
    assert_eq!(status, StatusCode::OK);
    let sentences = chapter["sentences"].as_array().unwrap();
    assert_eq!(sentences.len(), 3);
    // The characters are those of the block as the chapter's own answer gives it.
    let (_, text) = get(&app, &token, "/api/v1/books/editions/1/chapters/c000.json").await;
    let said = |s: &Value| -> String {
        let at = |key: &str| usize::try_from(s[key].as_u64().unwrap()).unwrap();
        let block = text["blocks"][at("block")]["x"].as_str().unwrap();
        block
            .chars()
            .skip(at("start"))
            .take(at("end") - at("start"))
            .collect()
    };
    assert_eq!(
        said(&sentences[1]),
        "Odile climbed the stairs twice a day with a can of oil."
    );
    assert_eq!(said(&sentences[2]), "“Why?” asked the boy.");
    assert_eq!(sentences[1]["audio"], "audio/a000.wav");
    for bad in ["2/c002.json", "2/c0.json", "1/c000.json", "9/c000.json"] {
        let (status, _) = get(&app, &token, &format!("{URI}/{bad}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }
    // A file changed since isn't the one that was matched.
    sqlx::query("UPDATE book_editions SET modified_at = 2 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(get(&app, &token, &first).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_recording_someone_may_not_hear_isnt_mentioned() {
    let root = tempfile::tempdir().unwrap();
    let (app, token, pool, _) = reader(root.path()).await;
    run(&pool, &Arc::new(Tones::default())).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let only = |library| Restriction {
        libraries: Some(vec![library]),
        max_age: None,
    };
    set_restriction(&pool, id, Some(&only(1))).await.unwrap();
    assert_eq!(get(&app, &token, URI).await.1, json!({"audiobooks": []}));
    let chapter = format!("{URI}/2/c000.json");
    assert_eq!(get(&app, &token, &chapter).await.0, StatusCode::NOT_FOUND);
    set_restriction(&pool, id, Some(&only(2))).await.unwrap();
    assert_eq!(get(&app, &token, URI).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, &token, &chapter).await.0, StatusCode::NOT_FOUND);
}
