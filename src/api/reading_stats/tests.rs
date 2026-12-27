use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// 2027-06-05 20:00 UTC, a Saturday, in seconds.
const SATURDAY: i64 = 1_812_225_600;
const DAY: i64 = 86_400;
const NOVEL: i64 = 1;
const AUDIO: i64 = 2;
const MANGA: i64 = 3;
const COMIC: i64 = 4;

/// A novel and its audiobook (one work), a manga of 200 pages and a comic of 10.
async fn library(pool: &SqlitePool) {
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'books', 'books', '/b', NULL), (2, 'audiobooks', 'audiobooks', '/a', NULL),
             (3, 'manga', 'comics', '/m', 'manga'), (4, 'comics', 'comics', '/c', NULL);
         INSERT INTO book_series (id, key, name) VALUES (1, 's', 'Ember Court');
         INSERT INTO book_works (id, key, title, series_id, series_number) VALUES
             (1, 'a', 'The Salt Road', NULL, NULL), (3, 'c', 'Ember Court', 1, '3'),
             (4, 'd', 'One Shot', NULL, NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title,
                 duration_seconds, pages, subjects, missing_since) VALUES
             (1, 1, 'a.epub', 'epub', 1, 1, 1, 1, 1, 1, 'The Salt Road', NULL, NULL,
                 '["Travel", "Travel"]', 5),
             (2, 2, 'a.m4b', 'm4b', 1, 1, 1, 1, 1, 1, 'The Salt Road', 9000, NULL, '[]', NULL),
             (3, 3, 'c.cbz', 'cbz', 1, 1, 1, 1, 1, 3, 'Ember Court 3', NULL, 200, '[]', NULL),
             (4, 4, 'd.cbz', 'cbz', 1, 1, 1, 1, 1, 4, 'One Shot', NULL, 10, '[]', NULL);
         INSERT INTO book_people (id, key, name) VALUES (1, 'o', 'Odile Renn'), (2, 'n', 'Narrator');
         INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
             (1, 1, 'author', 0), (2, 1, 'author', 0), (2, 2, 'narrator', 0);"#,
    )
    .execute(pool)
    .await
    .unwrap();
}

/// One sitting with `edition`, begun `at`: its minutes, and from and to how far through.
async fn read(pool: &SqlitePool, user: i64, edition: i64, at: i64, how: (i64, f64, f64)) {
    sqlx::query(
        "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at, last_at,
             read_ms, from_progression, progression, furthest)
         SELECT ?1, id, work_id, '', ?3 * 1000, ?3 * 1000, ?4 * 60000, ?5, ?6, ?6
         FROM book_editions WHERE id = ?2",
    )
    .bind(user)
    .bind(edition)
    .bind(at)
    .bind(how.0)
    .bind(how.1)
    .bind(how.2)
    .execute(pool)
    .await
    .unwrap();
}

async fn someone() -> (SqlitePool, Router, i64, String) {
    let pool = crate::db::open_in_memory().await;
    library(&pool).await;
    let user = auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
    let app = routes(pool.clone());
    (pool, app, user.id, token.unwrap().1)
}

async fn ask(app: &Router, token: &str, query: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(format!("/api/v1/me/stats/reading?{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn reading_and_listening_add_up_by_form_and_work() {
    let (pool, app, me, token) = someone().await;
    read(&pool, me, NOVEL, SATURDAY, (60, 0.0, 0.5)).await;
    read(&pool, me, AUDIO, SATURDAY + DAY, (90, 0.5, 0.96)).await;
    read(&pool, me, MANGA, SATURDAY + 2 * DAY, (30, 0.0, 0.25)).await;
    let (status, said) = ask(&app, &token, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&said["minutes"], &said["sittings"]),
        (&json!(180), &json!(3))
    );
    assert_eq!(
        (&said["started"], &said["finished"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(said["pages"], 50);
    assert_eq!(
        said["forms"],
        json!([
        { "form": "audiobooks", "minutes": 90, "started": 1, "finished": 1 },
        { "form": "books", "minutes": 60, "started": 1, "finished": 0 },
        { "form": "manga", "minutes": 30, "started": 1, "finished": 0 }])
    );
    assert_eq!(
        said["top_titles"],
        json!([
        { "title": { "edition_id": AUDIO, "title": "The Salt Road", "series": null,
            "number": null, "authors": ["Odile Renn"] }, "minutes": 150, "finished": true },
        { "title": { "edition_id": MANGA, "title": "Ember Court 3", "series": "Ember Court",
            "number": "3", "authors": [] }, "minutes": 30, "finished": false }])
    );
    assert_eq!(
        said["authors"],
        json!([{ "name": "Odile Renn", "minutes": 150 }])
    );
    let longest = &said["longest_sitting"];
    assert_eq!(
        (&longest["date"], &longest["minutes"]),
        (&json!("2027-06-06"), &json!(90))
    );
    // Before the audiobook, the ebook was the one read, though its file is gone now.
    let (_, first) = ask(&app, &token, &format!("to={}", SATURDAY + DAY)).await;
    assert_eq!(
        first["genres"],
        json!([{ "name": "Travel", "minutes": 60 }])
    );
}

#[tokio::test]
async fn a_work_is_finished_again_only_once_begun_again() {
    let (pool, app, me, token) = someone().await;
    for (day, from, to) in [
        (0, 0.0, 1.0),
        // A page turned back, and the end once more.
        (1, 0.9, 1.0),
        (10, 0.0, 0.3),
        (11, 0.3, 1.0),
    ] {
        read(&pool, me, NOVEL, SATURDAY + day * DAY, (10, from, to)).await;
    }
    let period =
        |from: i64, to: i64| format!("from={}&to={}", SATURDAY + from * DAY, SATURDAY + to * DAY);
    for (from, to, finished, again) in [(0, 1, 1, 0), (1, 5, 0, 0), (5, 11, 0, 0), (11, 12, 1, 1)] {
        let (_, said) = ask(&app, &token, &period(from, to)).await;
        assert_eq!(
            (&said["finished"], &said["again"]),
            (&json!(finished), &json!(again)),
            "days {from} to {to}"
        );
    }
}

#[tokio::test]
async fn a_short_comic_ends_on_its_last_page() {
    let (pool, app, me, token) = someone().await;
    // Where the tenth page of ten begins.
    read(&pool, me, COMIC, SATURDAY, (5, 0.0, 0.9)).await;
    read(&pool, me, MANGA, SATURDAY, (5, 0.0, 0.9)).await;
    read(&pool, me, NOVEL, SATURDAY, (5, 0.0, 0.9)).await;
    let (_, said) = ask(&app, &token, "").await;
    assert_eq!(
        (&said["started"], &said["finished"]),
        (&json!(3), &json!(1))
    );
    assert_eq!(said["forms"][1]["form"], "comics");
    assert_eq!(said["forms"][1]["finished"], 1);
}

#[tokio::test]
async fn its_yours_alone_and_what_you_cant_see_isnt_named() {
    let (pool, app, me, token) = someone().await;
    let admin = auth::testing::user(&pool, "bob", true).await;
    read(&pool, admin.id, NOVEL, SATURDAY, (60, 0.0, 0.5)).await;
    let (_, none) = ask(&app, &token, "").await;
    assert_eq!(
        (&none["minutes"], &none["longest_sitting"]),
        (&json!(0), &Value::Null)
    );
    read(&pool, me, NOVEL, SATURDAY, (60, 0.0, 0.5)).await;
    let only_comics = crate::access::Restriction {
        libraries: Some(vec![4]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, me, Some(&only_comics))
        .await
        .unwrap();
    let (_, said) = ask(&app, &token, "").await;
    assert_eq!(
        (&said["minutes"], &said["started"]),
        (&json!(60), &json!(1))
    );
    assert_eq!(said["longest_sitting"]["title"], Value::Null);
    for list in ["top_titles", "authors", "genres"] {
        assert_eq!(said[list], json!([]), "{list}");
    }
    for query in [
        "form=5",
        "from=5&to=5",
        "limit=0",
        "offset_minutes=900",
        "offset_changes=x",
    ] {
        assert_eq!(
            ask(&app, &token, query).await.0,
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    assert_eq!(ask(&app, "nobody", "").await.0, StatusCode::UNAUTHORIZED);
}

/// Every object in the answer has exactly the fields the contract gives it.
#[tokio::test]
async fn it_answers_as_documented() {
    let (pool, app, me, token) = someone().await;
    read(&pool, me, NOVEL, SATURDAY, (60, 0.0, 1.0)).await;
    let (_, said) = ask(&app, &token, "").await;
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schemas = &spec["components"]["schemas"];
    let fields = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let stats = &schemas["ReadingStats"]["properties"];
    let title = &schemas["ReadingStatsTitle"]["properties"];
    for (value, documented) in [
        (&said, stats),
        (&said["busiest_day"], &schemas["StatsDay"]["properties"]),
        (&said["months"][0], &stats["months"]["items"]["properties"]),
        (&said["authors"][0], &schemas["StatsShare"]["properties"]),
        (
            &said["longest_sitting"],
            &stats["longest_sitting"]["properties"],
        ),
        (&said["longest_sitting"]["title"], title),
        (&said["forms"][0], &stats["forms"]["items"]["properties"]),
        (
            &said["top_titles"][0],
            &stats["top_titles"]["items"]["properties"],
        ),
        (&said["top_titles"][0]["title"], title),
    ] {
        assert_eq!(fields(value), fields(documented));
    }
}
