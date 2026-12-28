//! Deezer's pictures of music not in the library, served to those a search listed them for.

use super::*;
use crate::deezer::pictures::{self, Picture};
use crate::deezer::testing::{self as fake, asked};

async fn rig() -> (Fixture, fake::Log) {
    let mut f = fixture(None).await;
    let (deezer, log) = fake::start().await;
    f.app = routes_picturing(
        f.pool.clone(),
        f.covers.path().join("music"),
        None,
        None,
        Some(Arc::new(deezer)),
    );
    turn(&f.pool, "on").await;
    (f, log)
}

async fn turn(pool: &SqlitePool, pictures: &str) {
    for (name, value) in [
        ("MELETE_DEEZER_SEARCH", "on"),
        ("MELETE_DEEZER_PICTURES", pictures),
    ] {
        sqlx::query("INSERT OR REPLACE INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
            .bind(name)
            .bind(value)
            .execute(pool)
            .await
            .unwrap();
    }
}

/// As a search by the fixture's user offering it: its address.
async fn offered(f: &Fixture, name: &str) -> String {
    let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'u'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let picture = Picture::named(name).unwrap();
    let all = std::collections::HashSet::from([picture.clone()]);
    let now = crate::db::unix_now();
    assert_eq!(
        pictures::offer(&f.pool, &all, user, now).await.unwrap(),
        all
    );
    picture.url()
}

#[tokio::test]
async fn a_picture_is_fetched_once_and_only_when_a_search_listed_it() {
    let (f, log) = rig().await;
    let uri = Picture::named(fake::PICTURE).unwrap().url();
    assert_eq!(get(&f, &uri, None).await.status(), StatusCode::NOT_FOUND);
    assert!(asked(&log).is_empty(), "nothing asked");

    assert_eq!(offered(&f, fake::PICTURE).await, uri);
    for _ in 0..2 {
        let response = get(&f, &uri, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(response.headers()[header::CACHE_CONTROL], COVER_CACHE);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes, fake::JPEG);
    }
    assert_eq!(asked(&log).len(), 1, "then kept");
    let bad = get(&f, &format!("{uri}?size=7"), None).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    let made_up = get(&f, "/api/v1/music/deezer-pictures/cover-..", None).await;
    assert_eq!(made_up.status(), StatusCode::NOT_FOUND);

    turn(&f.pool, "off").await;
    assert_eq!(get(&f, &uri, None).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn none_there_or_a_failure_is_believed_a_day_and_keeps_nothing() {
    let (f, log) = rig().await;
    for (name, status) in [
        (fake::NO_PICTURE, StatusCode::NOT_FOUND),
        (fake::NOT_A_PICTURE, StatusCode::NOT_FOUND),
        (fake::BROKEN_PICTURE, StatusCode::BAD_GATEWAY),
    ] {
        let before = asked(&log).len();
        let uri = offered(&f, name).await;
        assert_eq!(get(&f, &uri, None).await.status(), status, "{name}");
        let again = get(&f, &uri, None).await.status();
        assert_eq!(again, StatusCode::NOT_FOUND, "{name}");
        assert_eq!(asked(&log).len(), before + 1, "{name} asked once");
    }
    assert!(!f.covers.path().join("music/deezer-search").exists());
}
