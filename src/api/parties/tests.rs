use axum::body::Body;
use axum::extract::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;

async fn token(pool: &SqlitePool, user: i64) -> String {
    crate::auth::issue_token(pool, user, crate::auth::TokenKind::Session, "browser")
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
async fn members_make_list_rename_and_delete_their_parties() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'Show/e1.mkv', 1, 0, 1, 1, 1, 1, 1),
             (2, 1, 'Show/e2.mkv', 1, 0, 1, 1, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice_id = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob_id = crate::auth::testing::user(&pool, "bob", false).await.id;
    let (alice, bob) = (token(&pool, alice_id).await, token(&pool, bob_id).await);
    let app = routes(pool.clone());

    let (status, made) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": "Friday"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["name"], "Friday");
    assert_eq!(made["owner"], "alice");
    assert_eq!(made["you_made_it"], true);
    assert_eq!(made["place"], Value::Null);
    assert_eq!(made["history"], json!([]));
    assert_eq!(made["people"][0]["username"], "alice");
    let id = made["id"].as_i64().unwrap();
    let one = format!("/api/v1/parties/{id}");

    let (status, _) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": " "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Bob isn't in it: it isn't listed for him, and it's not there to him.
    let (_, listed) = send(&app, &bob, "GET", "/api/v1/parties", Value::Null).await;
    assert_eq!(listed, json!([]));
    let (status, _) = send(&app, &bob, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Once he's been in it, he sees it and where it got to, but can't rename or delete it.
    sqlx::query("INSERT INTO party_people (party_id, user_id, added_at) VALUES (?, ?, 0)")
        .bind(id)
        .bind(bob_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO party_progress (party_id, file_id, position_seconds, watched, updated_at)
         VALUES (?, 1, 0, 1, 100)",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, listed) = send(&app, &bob, "GET", "/api/v1/parties", Value::Null).await;
    assert_eq!(listed[0]["you_made_it"], false);
    assert_eq!(listed[0]["place"]["file_id"], 2);
    assert_eq!(listed[0]["place"]["kind"], "next");
    assert_eq!(listed[0]["last_watched_at"], 100);
    let (status, shown) = send(&app, &bob, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(shown["history"][0]["file_id"], 1);
    assert_eq!(shown["history"][0]["kind"], "watched");
    assert_eq!(shown["up_next"][0]["episode"], 2);
    let (status, _) = send(&app, &bob, "PATCH", &one, json!({"name": "Bob's"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, &bob, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, renamed) = send(&app, &alice, "PATCH", &one, json!({"name": "Saturday"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Saturday");
    let (status, _) = send(&app, &alice, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, &alice, "GET", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn watching_in_the_session_moves_the_partys_history_and_watching_alone_doesnt() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'Show/e1.mkv', 1, 0, 1, 1, 1, 1, 1),
             (2, 1, 'Show/e2.mkv', 1, 0, 1, 1, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice_id = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob_id = crate::auth::testing::user(&pool, "bob", false).await.id;
    let (alice, bob) = (token(&pool, alice_id).await, token(&pool, bob_id).await);
    let alice_phone = token(&pool, alice_id).await;
    let app = routes(pool.clone())
        .merge(super::super::watch_parties::routes(pool.clone()))
        .merge(super::super::playback::routes(
            pool.clone(),
            "ffprobe".into(),
        ));

    let (_, made) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": "Us"}),
    )
    .await;
    let id = made["id"].as_i64().unwrap();
    let session = format!("/api/v1/parties/{id}/session");
    let (status, _) = send(&app, &alice, "POST", &session, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "nothing to pick up yet");
    let (status, opened) = send(&app, &alice, "POST", &session, json!({"file_id": 1})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(opened["party"]["party"]["id"], id);
    assert_eq!(opened["party"]["party"]["name"], "Us");
    assert_eq!(opened["party"]["file_id"], 1);

    // Bob isn't in the party yet: he joins by its code, then it's listed for him.
    let (status, _) = send(&app, &bob, "POST", &format!("{session}/join"), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let code = opened["party"]["code"].clone();
    let (status, _) = send(
        &app,
        &bob,
        "POST",
        "/api/v1/watch-parties/join",
        json!({"code": code}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, listed) = send(&app, &bob, "GET", "/api/v1/parties", Value::Null).await;
    assert_eq!(listed[0]["session"]["devices"], 2);

    // Bob's report in the session moves the party on; Alice on her phone, alone, doesn't.
    let report = |at: f64| json!({"position_seconds": at, "duration_seconds": 1500.0});
    let (status, _) = send(&app, &bob, "PUT", "/api/v1/files/1/progress", report(300.0)).await;
    assert_eq!(status, StatusCode::OK);
    send(
        &app,
        &alice_phone,
        "PUT",
        "/api/v1/files/2/progress",
        report(700.0),
    )
    .await;
    let (_, shown) = send(
        &app,
        &alice,
        "GET",
        &format!("/api/v1/parties/{id}"),
        Value::Null,
    )
    .await;
    assert_eq!(shown["history"].as_array().unwrap().len(), 1);
    assert_eq!(shown["place"]["file_id"], 1);
    assert_eq!(shown["place"]["position_seconds"], 300.0);

    // Bob can't close it; Alice can, and then it's not open to join.
    let (status, _) = send(&app, &bob, "DELETE", &session, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, &alice, "DELETE", &session, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, &bob, "POST", &format!("{session}/join"), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Reopened, it picks up where the party was, 300 seconds into the first episode.
    let (_, reopened) = send(&app, &alice, "POST", &session, json!({})).await;
    assert_eq!(reopened["party"]["file_id"], 1);
    assert_eq!(reopened["party"]["position_ms"], 300_000);
    // Bob, listed for it now, joins from the party without a code.
    let (status, joined) = send(&app, &bob, "POST", &format!("{session}/join"), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(joined["party"]["id"], reopened["party"]["id"]);
}

// Adversarial review: edge cases found to fail on main.

#[tokio::test]
async fn opening_a_party_youre_not_in_says_no_more_than_opening_none() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f'),
             (2, 'kids', 'movies', '/k');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Film', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'Film/film.mkv', 1, 0, 1, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice_id = crate::auth::testing::user(&pool, "alice", false).await.id;
    let kid_id = crate::auth::testing::user(&pool, "kid", false).await.id;
    let only_kids = crate::access::Restriction {
        libraries: Some(vec![2]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, kid_id, Some(&only_kids))
        .await
        .unwrap();
    let (alice, kid) = (token(&pool, alice_id).await, token(&pool, kid_id).await);
    let app = routes(pool.clone());
    let (status, made) = send(
        &app,
        &alice,
        "POST",
        "/api/v1/parties",
        json!({"name": "Grown-ups"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = made["id"].as_i64().unwrap();
    let (status, opened) = send(
        &app,
        &alice,
        "POST",
        &format!("/api/v1/parties/{id}/session"),
        json!({"file_id": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{opened}");

    // The kid isn't in Alice's party: it must look just like a party that doesn't exist.
    let theirs = send(
        &app,
        &kid,
        "POST",
        &format!("/api/v1/parties/{id}/session"),
        json!({}),
    )
    .await;
    let none = send(
        &app,
        &kid,
        "POST",
        "/api/v1/parties/999999/session",
        json!({}),
    )
    .await;
    assert_eq!(theirs, none);
}
