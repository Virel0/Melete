//! Finding music on Deezer and asking for what it found.

use super::*;
use crate::deezer::testing::{self as fake, asked};
use crate::musicbrainz::testing as mb_fake;

async fn rig(on: bool) -> (SqlitePool, Router, fake::Log, String) {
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
    let (mb, _) = mb_fake::start(0).await;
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
