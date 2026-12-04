use axum::body::Body;
use axum::extract::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::access::{Restriction, set_restriction};

async fn token(pool: &SqlitePool, name: &str, user: i64) -> String {
    crate::auth::issue_token(pool, user, crate::auth::TokenKind::Session, name)
        .await
        .unwrap()
        .1
}

async fn send(
    app: &Router,
    token: &str,
    method: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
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
async fn friends_join_by_code_and_a_party_is_no_way_round_an_accounts_limits() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f'),
             (2, 'kids', 'movies', '/k');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Film (2020)', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'Film (2020)/film.mkv', 1, 0, 1, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let bob = crate::auth::testing::user(&pool, "bob", false).await;
    let kid = crate::auth::testing::user(&pool, "kid", false).await;
    let restriction = Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    set_restriction(&pool, kid.id, Some(&restriction))
        .await
        .unwrap();
    let (a, b, k) = (
        token(&pool, "alice", alice.id).await,
        token(&pool, "bob", bob.id).await,
        token(&pool, "kid", kid.id).await,
    );
    let app = routes(pool.clone());

    let (status, started) = send(
        &app,
        &a,
        "POST",
        "/api/v1/watch-parties",
        json!({"file_id": 1, "position_ms": 0, "playing": true, "guest_max_bitrate": 8000000}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert!(started["server_time"].is_i64());
    let (id, code) = (
        started["party"]["id"].as_i64().unwrap(),
        started["party"]["code"].as_str().unwrap().to_owned(),
    );
    assert_eq!(started["party"]["movie_id"], 1);

    let (status, joined) = send(
        &app,
        &b,
        "POST",
        "/api/v1/watch-parties/join",
        json!({"code": code}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    let (status, refused) = send(
        &app,
        &k,
        "POST",
        "/api/v1/watch-parties/join",
        json!({"code": code}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, _) = send(
        &app,
        &b,
        "POST",
        "/api/v1/watch-parties/join",
        json!({"code": "ZZZZZZ"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Bob pauses; a change against an old version is a conflict; Bob can't end it.
    let uri = format!("/api/v1/watch-parties/{id}");
    let pause = json!({"version": 1, "file_id": 1, "position_ms": 5000, "playing": false});
    let (status, paused) = send(&app, &b, "PUT", &uri, pause.clone()).await;
    assert_eq!(
        (status, paused["party"]["version"].clone()),
        (StatusCode::OK, json!(2))
    );
    assert_eq!(
        send(&app, &a, "PUT", &uri, pause).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(&app, &b, "DELETE", &uri, Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    // The kid, not in it, doesn't see it.
    assert_eq!(
        send(&app, &k, "GET", &uri, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, &a, "DELETE", &uri, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, none) = send(&app, &b, "GET", "/api/v1/watch-parties", Value::Null).await;
    assert_eq!(none, json!([]));
}

#[tokio::test]
async fn the_hosts_player_says_what_plays_next() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Film (2020)', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'Film (2020)/film.mkv', 1, 0, 1, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let host = token(&pool, "tv", alice.id).await;
    let app = routes(pool.clone());
    let film = json!({"file_id": 1, "position_ms": 0, "playing": true});
    let (status, started) = send(&app, &host, "POST", "/api/v1/watch-parties", film).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let uri = format!("/api/v1/watch-parties/{}/up-next", started["party"]["id"]);
    let next = json!({"file_id": 1, "starts_at": 1_800_000_000_000_i64});
    let (status, answer) = send(&app, &host, "PUT", &uri, next).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["party"]["up_next"],
        json!({"file_id": 1, "title": "Film", "starts_at": 1_800_000_000_000_i64})
    );
    let (status, _) = send(&app, &host, "PUT", &uri, json!({"file_id": 1})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a time to start");
    let (status, answer) = send(&app, &host, "PUT", &uri, json!({"file_id": null})).await;
    assert_eq!(
        (status, answer["party"]["up_next"].clone()),
        (StatusCode::OK, Value::Null)
    );
}

// Adversarial review: edge cases found to fail on main.

/// A grown-ups' film in library 1 and a cartoon in library 2; Alice sees both, the kid only
/// library 2. Alice's device is in a party playing the cartoon, the kid's device joined it.
async fn family_party() -> (SqlitePool, Router, String, String, i64) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f'),
             (2, 'kids', 'movies', '/k');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Grownup Thriller (2020)', 'Grownup Thriller', 1),
                    (2, 2, 'Cartoon (2020)', 'Cartoon', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'Grownup Thriller (2020)/a.mkv', 1, 0, 1, 1, 1),
                    (2, 2, 'Cartoon (2020)/c.mkv', 1, 0, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let kid = crate::auth::testing::user(&pool, "kid", false).await;
    let restriction = Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    set_restriction(&pool, kid.id, Some(&restriction))
        .await
        .unwrap();
    let (a, k) = (
        token(&pool, "alice", alice.id).await,
        token(&pool, "kid", kid.id).await,
    );
    let app = routes(pool.clone());
    let cartoon = json!({"file_id": 2, "position_ms": 0, "playing": true});
    let (status, started) = send(&app, &a, "POST", "/api/v1/watch-parties", cartoon).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let id = started["party"]["id"].as_i64().unwrap();
    let code = started["party"]["code"].as_str().unwrap().to_owned();
    let (status, joined) = send(
        &app,
        &k,
        "POST",
        "/api/v1/watch-parties/join",
        json!({"code": code}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    (pool, app, a, k, id)
}

#[tokio::test]
async fn a_restricted_member_isnt_told_the_title_of_what_the_host_queues_next() {
    let (_pool, app, a, k, id) = family_party().await;
    // Alice's player counts down to the grown-ups' film, which the kid may not see.
    let uri = format!("/api/v1/watch-parties/{id}/up-next");
    let next = json!({"file_id": 1, "starts_at": 1_800_000_000_000_i64});
    let (status, answer) = send(&app, &a, "PUT", &uri, next).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, seen) = send(
        &app,
        &k,
        "GET",
        &format!("/api/v1/watch-parties/{id}"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !seen.to_string().contains("Grownup Thriller"),
        "the kid's view names a film their account can't see: {}",
        seen["party"]["up_next"]
    );
}

#[tokio::test]
async fn a_hosts_far_off_up_next_time_doesnt_break_the_party_for_everyone() {
    let (_pool, app, a, k, id) = family_party().await;
    let next = json!({"file_id": 2, "starts_at": i64::MAX});
    let uri = format!("/api/v1/watch-parties/{id}/up-next");
    let (status, answer) = send(&app, &a, "PUT", &uri, next).await;
    // Refusing a time no countdown can reach is fine; taking it must leave the party working.
    if status == StatusCode::OK {
        let waiting = format!("/api/v1/watch-parties/{id}/waiting");
        let (status, body) = send(&app, &k, "PUT", &waiting, json!({"waiting": true})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let ready = send(&app, &k, "PUT", &waiting, json!({"waiting": false})).await;
        // Whatever that answered, the party must still be there to see for everyone in it.
        let (status, body) = send(&app, &a, "GET", "/api/v1/watch-parties", Value::Null).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "the host's list of parties: {body}; ready again was {ready:?}"
        );
    } else {
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    }
}

#[tokio::test]
async fn everyone_can_still_pause_once_the_file_playing_is_replaced_by_an_upgrade() {
    let (pool, app, a, _k, id) = family_party().await;
    // An upgrade of the cartoon is retired mid-session, as `upgrades::retiring` does: the new
    // file takes the old one's place and the old one goes missing.
    sqlx::raw_sql(
        "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (3, 2, 'Cartoon (2020)/c.2160p.mkv', 2, 0, 2, 2, 2);
         UPDATE media_files SET missing_since = 1 WHERE id = 2;",
    )
    .execute(&pool)
    .await
    .unwrap();
    {
        let mut conn = pool.acquire().await.unwrap();
        crate::library::carry_progress(&mut conn, 2, 3, true)
            .await
            .unwrap();
    }
    let uri = format!("/api/v1/watch-parties/{id}");
    let (status, now) = send(&app, &a, "GET", &uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    // The host pauses what the party says it plays, at the version it says it's at.
    let pause = json!({
        "version": now["party"]["version"],
        "file_id": now["party"]["file_id"],
        "position_ms": 5000,
        "playing": false,
    });
    let (status, body) = send(&app, &a, "PUT", &uri, pause).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
