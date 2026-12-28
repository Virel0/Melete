//! Finding music on Deezer and asking for what it found.

use super::*;
use crate::deezer::testing::{self as fake, asked};
use crate::musicbrainz::testing as mb_fake;

async fn rig(on: bool) -> (SqlitePool, Router, fake::Log, String) {
    rig_busy(on, 0).await
}

/// [`rig`], with MusicBrainz busy for its first `busy` requests.
async fn rig_busy(on: bool, busy: usize) -> (SqlitePool, Router, fake::Log, String) {
    let pool = db::open_in_memory().await;
    let bob = token(&pool, "bob", false).await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (4, 'music', 'music', '/music')",
    )
    .execute(&pool)
    .await
    .unwrap();
    if on {
        turn(&pool, "on").await;
    }
    let (deezer, log) = fake::start().await;
    let (mb, _) = mb_fake::start(busy).await;
    let app = routes_finding(
        pool.clone(),
        Some(Arc::new(mb)),
        Sources::default(),
        None,
        Some(Arc::new(deezer)),
    );
    (pool, app, log, bob)
}

async fn turn(pool: &SqlitePool, value: &str) {
    sqlx::query(
        "INSERT OR REPLACE INTO settings (name, value, updated_at)
         VALUES ('MELETE_DEEZER_SEARCH', ?, 0)",
    )
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

const SEARCH: &str = "/api/v1/requests/search/music?kind=song&q=creep";

#[tokio::test]
async fn music_is_found_on_deezer_only_while_its_on_and_asked_for_by_its_id() {
    let (pool, app, log, bob) = rig(false).await;
    let (status, body) = send(&app, "GET", SEARCH, &bob, None).await;
    assert_eq!(
        (status, &body["source"]),
        (StatusCode::OK, &json!("MusicBrainz"))
    );
    assert_eq!(body["results"][0]["deezer_id"], Value::Null);
    let song = json!({"kind": "song", "deezer_id": fake::PARANOID_ANDROID});
    let (status, body) = send(&app, "POST", "/api/v1/requests", &bob, Some(song.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(asked(&log).is_empty(), "nothing leaves while it's off");

    turn(&pool, "on").await;
    let (status, body) = send(&app, "GET", SEARCH, &bob, None).await;
    assert_eq!(
        (status, &body["source"]),
        (StatusCode::OK, &json!("Deezer"))
    );
    let first = &body["results"][0];
    assert_eq!(
        (
            &first["title"],
            &first["deezer_id"],
            &first["mb_recording_id"]
        ),
        (&json!("Creep"), &json!(fake::CREEP), &Value::Null)
    );
    // The search apps have asked for all along still gives MusicBrainz's.
    let (_, body) = send(
        &app,
        "GET",
        "/api/v1/requests/search?kind=song&q=creep",
        &bob,
        None,
    )
    .await;
    assert_eq!(body[0]["mb_recording_id"], json!(mb_fake::PARANOID_ANDROID));
    assert!(body[0].get("deezer_id").is_none());

    let (status, body) = send(&app, "POST", "/api/v1/requests", &bob, Some(song)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        (&body["mb_recording_id"], &body["title"]),
        (
            &json!(mb_fake::PARANOID_ANDROID),
            &json!("Paranoid Android")
        )
    );
    // One MusicBrainz doesn't know by its code is asked for by name, and then says so.
    let creep = json!({"kind": "song", "deezer_id": fake::CREEP});
    let (status, body) = send(&app, "POST", "/api/v1/requests", &bob, Some(creep)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        (&body["title"], &body["artist"], &body["mb_recording_id"]),
        (&json!("Creep"), &json!("Radiohead"), &Value::Null)
    );
    let (_, found) = send(&app, "GET", SEARCH, &bob, None).await;
    assert_eq!(found["results"][0]["requested"], body["id"]);
}

#[tokio::test]
async fn an_album_and_an_artist_found_on_deezer_become_musicbrainzs() {
    let (_, app, _, bob) = rig(true).await;
    for (new, id, value) in [
        (
            json!({"kind": "album", "deezer_id": fake::OK_COMPUTER_DELUXE}),
            "mb_release_group_id",
            mb_fake::OK_COMPUTER,
        ),
        (
            json!({"kind": "artist", "deezer_id": fake::RADIOHEAD}),
            "mb_artist_id",
            mb_fake::RADIOHEAD,
        ),
    ] {
        let (status, body) = send(&app, "POST", "/api/v1/requests", &bob, Some(new)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body[id], json!(value));
    }
    let other = json!({"kind": "artist", "deezer_id": fake::OTHER_RADIOHEAD});
    let (status, body) = send(&app, "POST", "/api/v1/requests", &bob, Some(other)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (_, mine) = send(&app, "GET", "/api/v1/requests", &bob, None).await;
    assert_eq!(mine["total"], 2, "nothing kept for the one it can't tell");
}

#[tokio::test]
async fn deezers_pictures_come_with_results_only_while_theyre_on() {
    let (pool, app, log, bob) = rig(true).await;
    let posters = async |kind: &str| {
        let uri = format!("/api/v1/requests/search/music?kind={kind}&q=radiohead");
        let (status, body) = send(&app, "GET", &uri, &bob, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["results"][0]["poster"].clone()
    };
    for kind in ["artist", "album", "song"] {
        assert_eq!(posters(kind).await, Value::Null, "{kind}");
    }
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at)
         VALUES ('MELETE_DEEZER_PICTURES', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let cover = json!(format!("/api/v1/music/deezer-pictures/{}", fake::PICTURE));
    assert_eq!(posters("album").await, cover);
    assert_eq!(posters("song").await, cover, "its album's");
    assert_eq!(posters("artist").await, Value::Null, "Deezer has none");
    let fetched = asked(&log).iter().any(|a| a.starts_with("images/"));
    assert!(!fetched, "only once it's looked at");
}

#[tokio::test]
async fn while_musicbrainz_is_busy_its_kept_to_look_up_and_can_be_taken_back() {
    let (pool, app, _, bob) = rig_busy(true, usize::MAX).await;
    let eve = token(&pool, "eve", false).await;
    let album = json!({"kind": "album", "deezer_id": fake::OK_COMPUTER});
    let (status, kept) = send(&app, "POST", "/api/v1/requests", &bob, Some(album.clone())).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{kept}");
    assert_eq!(
        (&kept["state"], &kept["title"], &kept["artist"]),
        (
            &json!("looking_up"),
            &json!("OK Computer"),
            &json!("Radiohead")
        )
    );
    let (_, requests) = send(&app, "GET", "/api/v1/requests", &bob, None).await;
    assert_eq!(requests["total"], 0);
    // Again is the same one, and it's nobody else's to see or take back.
    send(&app, "POST", "/api/v1/requests", &bob, Some(album)).await;
    let list = "/api/v1/requests/looking-up";
    let (_, mine) = send(&app, "GET", list, &bob, None).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let (_, theirs) = send(&app, "GET", list, &eve, None).await;
    assert_eq!(theirs, json!([]));
    let one = format!("{list}/{}", kept["id"]);
    for (who, status) in [
        (&eve, StatusCode::NOT_FOUND),
        (&bob, StatusCode::NO_CONTENT),
        (&bob, StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(&app, "DELETE", &one, who, None).await.0, status);
    }
    // A choice that's an admin's to make is refused, not kept.
    let chosen = json!({"kind": "album", "deezer_id": fake::OK_COMPUTER, "library_id": 4});
    let (status, _) = send(&app, "POST", "/api/v1/requests", &bob, Some(chosen)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, "GET", list, &bob, None).await.1, json!([]));
}

#[tokio::test]
async fn asking_again_once_musicbrainz_answers_takes_it_off_the_list() {
    let (pool, app, _, bob) = rig(true).await;
    let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'bob'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let new = NewRequest {
        kind: "album".into(),
        deezer_id: Some(fake::OK_COMPUTER),
        ..NewRequest::default()
    };
    let album = json!({"kind": "album", "deezer_id": fake::OK_COMPUTER});
    // Made, and then asked for already: off the list either way.
    for status in [StatusCode::CREATED, StatusCode::CONFLICT] {
        let called = ("OK Computer".to_owned(), None);
        let kept = crate::asked_later::keep(&pool, user, &new, called, 0).await;
        kept.unwrap().unwrap();
        let answer = send(&app, "POST", "/api/v1/requests", &bob, Some(album.clone())).await;
        assert_eq!(answer.0, status);
        let left = crate::asked_later::list(&pool, user).await.unwrap();
        assert!(left.is_empty(), "{status}");
    }
}
