//! A book's and a comic's moods, set by hand or from the file beside them.

use super::text::book;
use super::*;

/// An admin's token.
async fn admin(pool: &sqlx::SqlitePool) -> String {
    let admin = crate::auth::testing::user(pool, "admin", true).await;
    crate::auth::issue_token(pool, admin.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

/// Sets edition `id`'s moods to `moods` as `token`.
async fn set(pool: &sqlx::SqlitePool, token: &str, id: i64, moods: &Value) -> (StatusCode, Value) {
    let request = Request::put(format!("/api/v1/manage/books/editions/{id}/moods"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(json!({ "moods": moods }).to_string()))
        .unwrap();
    let response = crate::api::books_managed::routes(pool.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn mood(href: &str, block: i64, mood: &str, intensity: i64) -> Value {
    json!({"href": href, "block": block, "mood": mood, "intensity": intensity})
}

const NONE: &str = r#"{"from":null,"moods":[]}"#;
const URI: &str = "/api/v1/books/editions/1/moods";

#[tokio::test]
async fn an_admin_sets_a_books_moods_by_hand() {
    let (app, token, pool, _library, _cache) = book().await;
    let none: Value = serde_json::from_str(NONE).unwrap();
    assert_eq!(get(&app, &token, URI).await, (StatusCode::OK, none.clone()));
    let admin = admin(&pool).await;
    // Kept in reading order, however they're sent.
    let (first, scene, second) = (
        mood("chapters/c000.json", 0, "calm", 1),
        mood("chapters/c000.json", 3, "tense", 3),
        mood("chapters/c001.json", 0, "grand", 2),
    );
    let asked = json!([second, scene, first]);
    let kept = json!({"from": "hand", "moods": [first, scene, second]});
    assert_eq!(
        set(&pool, &admin, 1, &asked).await,
        (StatusCode::OK, kept.clone())
    );
    assert_eq!(get(&app, &token, URI).await, (StatusCode::OK, kept));
    // Set again, they replace the ones before; none removes them.
    let one = json!([mood("chapters/c001.json", 0, "sad", 2)]);
    set(&pool, &admin, 1, &one).await;
    assert_eq!(get(&app, &token, URI).await.1["moods"], one);
    // A book that lost its second chapter since keeps only what it still has.
    sqlx::query("DELETE FROM book_chapters WHERE number = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(get(&app, &token, URI).await.1, none);
    assert_eq!(set(&pool, &admin, 1, &json!([])).await.1, none);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM book_moods")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn moods_that_make_no_sense_change_nothing() {
    let (app, token, pool, _library, _cache) = book().await;
    let admin = admin(&pool).await;
    let first = mood("chapters/c000.json", 0, "calm", 1);
    set(&pool, &admin, 1, &json!([first])).await;
    for bad in [
        json!([mood("chapters/c002.json", 0, "calm", 1)]),
        json!([mood("chapters/c0.json", 0, "calm", 1)]),
        json!([mood("p000.jpg", 0, "calm", 1)]),
        json!([mood("chapters/c000.json", -1, "calm", 1)]),
        json!([mood("chapters/c000.json", 0, "calm", 0)]),
        json!([mood("chapters/c000.json", 0, "calm", 4)]),
        json!([mood("chapters/c000.json", 0, "bored", 1)]),
        json!([first, first]),
        json!(vec![first.clone(); 2001]),
    ] {
        let status = set(&pool, &admin, 1, &bad).await.0;
        assert!(status.is_client_error(), "{status} for {bad}");
        assert_eq!(get(&app, &token, URI).await.1["moods"], json!([first]));
    }
    // Only an admin sets them, and only for what's there.
    assert_eq!(
        set(&pool, &token, 1, &json!([])).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        set(&pool, &admin, 9, &json!([])).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_file_beside_the_book_gives_its_moods_until_an_admin_does() {
    let (app, token, pool, library, _cache) = book().await;
    let file = library.path().join("Dune.epub.moods.json");
    let first = mood("chapters/c000.json", 0, "eerie", 2);
    // What a person writing one may leave out, and what an answer saved as a file carries.
    std::fs::write(
        &file,
        r#"{"from": "hand", "moods": [{"href": "chapters/c000.json", "mood": "eerie"}]}"#,
    )
    .unwrap();
    let from_file = json!({"from": "file", "moods": [first]});
    assert_eq!(get(&app, &token, URI).await.1, from_file);
    let admin = admin(&pool).await;
    let own = json!([mood("chapters/c001.json", 0, "warm", 3)]);
    set(&pool, &admin, 1, &own).await;
    assert_eq!(
        get(&app, &token, URI).await.1,
        json!({"from": "hand", "moods": own})
    );
    assert_eq!(set(&pool, &admin, 1, &json!([])).await.1, from_file);
    // A file that isn't one of these is as none.
    for bad in [
        "not json",
        r#"{"moods": [{"href": "chapters/c099.json", "mood": "calm"}]}"#,
        &format!(r#"{{"moods": [], "x": "{}"}}"#, "x".repeat(300 << 10)),
    ] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(get(&app, &token, URI).await.1.to_string(), NONE);
    }
    #[cfg(unix)]
    {
        // Nor is a link out of the library.
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), from_file.to_string()).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(outside.path(), &file).unwrap();
        assert_eq!(get(&app, &token, URI).await.1.to_string(), NONE);
    }
}

#[tokio::test]
async fn a_comics_moods_start_at_its_pages() {
    let (app, token, pool, library, _cache) = comics().await;
    let admin = admin(&pool).await;
    let pages = json!([
        mood("p000.jpg", 0, "calm", 2),
        mood("p001.jpg", 0, "dark", 3)
    ]);
    assert_eq!(set(&pool, &admin, 1, &pages).await.0, StatusCode::OK);
    assert_eq!(get(&app, &token, URI).await.1["moods"], pages);
    for bad in [
        mood("p001.jpg", 1, "dark", 3),
        mood("p0001.jpg", 0, "dark", 3),
        mood("p002.jpg", 0, "dark", 3),
    ] {
        assert_eq!(
            set(&pool, &admin, 1, &json!([bad])).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    // A folder of pages has its file beside it, not in it.
    std::fs::write(
        library.path().join("c01.moods.json"),
        json!({"moods": [mood("p000.jpg", 0, "sad", 1)]}).to_string(),
    )
    .unwrap();
    let (_, strip) = get(&app, &token, "/api/v1/books/editions/2/moods").await;
    assert_eq!(
        (&strip["from"], &strip["moods"][0]["mood"]),
        (&json!("file"), &json!("sad"))
    );
    // Hidden from whoever may not see the comic.
    let reader: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'reader'")
        .fetch_one(&pool)
        .await
        .unwrap();
    set_restriction(
        &pool,
        reader,
        Some(&Restriction {
            libraries: None,
            max_age: Some(7),
        }),
    )
    .await
    .unwrap();
    assert_eq!(get(&app, &token, URI).await.0, StatusCode::NOT_FOUND);
}
