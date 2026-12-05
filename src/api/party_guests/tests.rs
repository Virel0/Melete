use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;

struct Fixture {
    app: Router,
    pool: SqlitePool,
    host: String,
    party: i64,
    _library: tempfile::TempDir,
}

const CONTENT: &[u8] = b"a film's bytes";

/// A household device in a party playing a real file; another file to move on to.
async fn fixture(cap: Option<i64>) -> Fixture {
    let library = tempfile::tempdir().unwrap();
    std::fs::create_dir(library.path().join("Film")).unwrap();
    std::fs::write(library.path().join("Film/a.mkv"), CONTENT).unwrap();
    std::fs::write(library.path().join("Film/b.mkv"), CONTENT).unwrap();
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '{}');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Film', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'Film/a.mkv', 14, 0, 1, 1, 1), (2, 1, 'Film/b.mkv', 14, 0, 1, 1, 1);",
        library.path().display()
    )))
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let (token_id, host) =
        crate::auth::issue_token(&pool, alice.id, crate::auth::TokenKind::Session, "tv")
            .await
            .unwrap();
    let film = crate::watch_party::State {
        file_id: 1,
        position_ms: 0,
        playing: true,
    };
    let party = crate::watch_party::start(&pool, (alice.id, token_id), &film, cap)
        .await
        .unwrap()
        .unwrap();
    let app = super::super::watch_parties::routes(pool.clone())
        .merge(routes(pool.clone(), PathBuf::from("ffprobe")))
        .merge(super::super::playback::routes(
            pool.clone(),
            "ffprobe".into(),
        ));
    Fixture {
        app,
        pool,
        host,
        party,
        _library: library,
    }
}

async fn send(f: &Fixture, request: Request) -> (StatusCode, HeaderMap, Value) {
    let response = f.app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn json_request(method: &str, uri: &str, auth: Option<(&str, &str)>, body: Value) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some((name, value)) = auth {
        builder = builder.header(name, value);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

/// An invite made by the host, and a guest in by it: their pass and cookie.
async fn guest_in(f: &Fixture, name: &str) -> (String, String) {
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/invites", f.party);
    let (status, _, made) = send(
        f,
        json_request("POST", &uri, Some(("authorization", &bearer)), Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let invite = made["invite"].as_str().unwrap().to_owned();
    let lookup = crate::watch_party::guests::lookup(&invite);
    assert_eq!(made["path"], format!("/g/{lookup}#/guest/{invite}"));
    // The whole link only once the address for guests is set.
    let base: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE name = 'MELETE_PARTY_URL'")
            .fetch_optional(&f.pool)
            .await
            .unwrap();
    let whole = base.map(|base| format!("{base}/g/{lookup}#/guest/{invite}"));
    assert_eq!(made["link"], json!(whole));
    let (status, headers, joined) = send(
        f,
        json_request(
            "POST",
            "/api/v1/party/join",
            None,
            json!({"invite": invite, "name": name}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{joined}");
    let set = headers[header::SET_COOKIE].to_str().unwrap().to_owned();
    assert!(
        set.contains("; Path=/api/v1/party; HttpOnly; SameSite=Strict"),
        "{set}"
    );
    let cookie = set.split(';').next().unwrap().to_owned();
    (joined["pass"].as_str().unwrap().to_owned(), cookie)
}

#[tokio::test]
async fn a_guest_follows_plays_and_streams_their_party_and_reaches_nothing_else() {
    let f = fixture(None).await;
    let (pass, cookie) = guest_in(&f, "Sam").await;
    let with_cookie = Some(("cookie", cookie.as_str()));

    let (status, _, seen) = send(
        &f,
        json_request("GET", "/api/v1/party", with_cookie, Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["party"]["title"], "Film");
    assert!(!seen.to_string().contains("alice"));
    // Exactly the documented fields, so nothing of the household slips in unnoticed.
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let fields = |schema: &str| -> std::collections::BTreeSet<String> {
        spec["components"]["schemas"][schema]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    let keys = |v: &Value| -> std::collections::BTreeSet<String> {
        v.as_object().unwrap().keys().cloned().collect()
    };
    assert_eq!(keys(&seen), fields("GuestPartyAnswer"));
    assert_eq!(keys(&seen["party"]), fields("GuestParty"));

    // A change by cookie needs the web header; with it, the guest pauses the party.
    let pause = json!({"version": 1, "position_ms": 4000, "playing": false});
    let (status, _, _) = send(
        &f,
        json_request("PUT", "/api/v1/party", with_cookie, pause.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let mut request = json_request("PUT", "/api/v1/party", with_cookie, pause);
    request
        .headers_mut()
        .insert(WEB_HEADER, HeaderValue::from_static("1"));
    let (status, _, paused) = send(&f, request).await;
    assert_eq!(
        (status, paused["party"]["playing"].clone()),
        (StatusCode::OK, json!(false))
    );

    // The stream link opens the file, as a guest's link.
    let bearer = format!("Bearer {pass}");
    let with_pass = Some(("authorization", bearer.as_str()));
    let (_, _, link) = send(
        &f,
        json_request("POST", "/api/v1/party/play", with_pass, Value::Null),
    )
    .await;
    let url = link["stream_url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("/api/v1/stream/mls_g"), "{url}");
    let stream = f
        .app
        .clone()
        .oneshot(Request::get(&url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    assert_eq!(
        &stream.into_body().collect().await.unwrap().to_bytes()[..],
        CONTENT
    );

    // Hidden from whoever let the guest in, the file stops for the guest too.
    let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let hidden = crate::access::Restriction {
        libraries: Some(vec![]),
        max_age: None,
    };
    crate::access::set_restriction(&f.pool, alice, Some(&hidden))
        .await
        .unwrap();
    let refused = f
        .app
        .clone()
        .oneshot(Request::get(&url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    crate::access::set_restriction(&f.pool, alice, None)
        .await
        .unwrap();

    // A pass is no sign-in: the household's own routes refuse it.
    let (status, _, _) = send(
        &f,
        json_request("GET", "/api/v1/watch-parties", with_pass, Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &f,
        json_request("GET", "/api/v1/files/1", with_pass, Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The host moves the party on: the old link stops; a new one opens the new file.
    let host = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}", f.party);
    let next = json!({"version": 2, "file_id": 2, "position_ms": 0, "playing": true});
    let (status, _, _) = send(
        &f,
        json_request("PUT", &uri, Some(("authorization", &host)), next),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stale = f
        .app
        .clone()
        .oneshot(Request::get(&url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::NOT_FOUND);
    let (_, _, link) = send(
        &f,
        json_request("POST", "/api/v1/party/play", with_pass, Value::Null),
    )
    .await;
    assert_eq!(link["file_id"], 2);
    // The guest is told who moved it on by first name, never by username.
    let (_, _, seen) = send(
        &f,
        json_request("GET", "/api/v1/party", with_cookie, Value::Null),
    )
    .await;
    assert_eq!(
        (
            seen["party"]["last_change"]["by"].clone(),
            seen["party"]["last_change"]["kind"].clone()
        ),
        (json!("Alice"), json!("next"))
    );
    assert!(!seen.to_string().contains("alice"), "{seen}");

    // Sent away: the pass ends.
    let guest: i64 = sqlx::query_scalar("SELECT id FROM watch_party_guests")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let away = format!("/api/v1/watch-parties/{}/guests/{guest}", f.party);
    let (status, _, _) = send(
        &f,
        json_request("DELETE", &away, Some(("authorization", &host)), Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &f,
        json_request("GET", "/api/v1/party", with_pass, Value::Null),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_capped_party_refuses_guests_a_stream_over_its_cap_and_invites_are_spent_once() {
    let f = fixture(Some(1_000)).await;
    sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_PARTY_URL', 'https://watch.example.com', 0)")
        .execute(&f.pool)
        .await
        .unwrap();
    let (pass, _) = guest_in(&f, "Sam").await;
    let bearer = format!("Bearer {pass}");
    let with_pass = Some(("authorization", bearer.as_str()));
    let (_, _, link) = send(
        &f,
        json_request("POST", "/api/v1/party/play", with_pass, Value::Null),
    )
    .await;
    assert_eq!(link["max_bitrate"], 1_000);
    let url = link["stream_url"].as_str().unwrap().to_owned();
    let stream = f
        .app
        .clone()
        .oneshot(Request::get(&url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        stream.status(),
        StatusCode::FORBIDDEN,
        "the guest is asked to convert"
    );
    // The household's own stream isn't held to the guests' cap.
    let host = format!("Bearer {}", f.host);
    let (_, _, own) = send(
        &f,
        json_request(
            "POST",
            "/api/v1/files/1/play",
            Some(("authorization", &host)),
            Value::Null,
        ),
    )
    .await;
    let own = own["stream_url"].as_str().unwrap().to_owned();
    let stream = f
        .app
        .clone()
        .oneshot(Request::get(&own).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);

    // A wrong or reused invite lets no one in.
    for invite in ["mpi_nope", "nonsense"] {
        let (status, _, _) = send(
            &f,
            json_request(
                "POST",
                "/api/v1/party/join",
                None,
                json!({"invite": invite, "name": "X"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_tunnel_invite_needs_the_tunnel_and_comes_with_a_peer_for_the_guest() {
    let f = fixture(None).await;
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/tunnel-invites", f.party);
    let ask = || json_request("POST", &uri, Some(("authorization", &bearer)), Value::Null);
    let (status, _, off) = send(&f, ask()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{off}");

    let slot = Arc::new(crate::tunnel::Slot::default());
    let settings = crate::tunnel::Settings {
        port: 0,
        endpoint: "melete.example:51820".into(),
        net: (std::net::Ipv4Addr::new(10, 73, 0, 0), 24),
    };
    let tunnel = crate::tunnel::Tunnel::start(&f.pool, settings, Router::new())
        .await
        .unwrap();
    slot.set(tunnel);
    let with_tunnel = Fixture {
        app: super::super::watch_parties::routes_with(f.pool.clone(), Arc::default(), slot),
        pool: f.pool.clone(),
        host: f.host.clone(),
        party: f.party,
        _library: tempfile::tempdir().unwrap(),
    };
    let (status, _, made) = send(&with_tunnel, ask()).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["address"], "10.73.0.2");
    assert_eq!(made["server"], "http://10.73.0.1");
    let config = made["wireguard_config"].as_str().unwrap();
    assert!(config.starts_with("[Interface]\nPrivateKey = "), "{config}");
    assert!(config.contains("\nAllowedIPs = 10.73.0.1/32\nEndpoint = melete.example:51820\n"));
    // And as a QR code a phone's WireGuard app reads the same config from.
    let qr = made["wireguard_config_qr"].as_str().unwrap();
    assert_eq!(crate::qr::testing::read(qr), config);
    // Its invite lets a guest in as any other does.
    let join = json!({"invite": made["invite"], "name": "Sam"});
    let (status, _, _) = send(&f, json_request("POST", "/api/v1/party/join", None, join)).await;
    assert_eq!(status, StatusCode::CREATED);
    // No guest came through that one's peer, so it's still unused: four more, then no more.
    for _ in 0..4 {
        let (status, _, _) = send(&with_tunnel, ask()).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let invites = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM watch_party_invites")
            .fetch_one(&f.pool)
            .await
            .unwrap()
    };
    let before = invites().await;
    let (status, _, refused) = send(&with_tunnel, ask()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{refused}");
    // And it leaves no invite behind.
    assert_eq!(invites().await, before);
}

#[tokio::test]
async fn a_guests_tunnel_peer_takes_its_own_invite_and_carries_its_own_guest_alone() {
    let f = fixture(None).await;
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/invites", f.party);
    let mut invites = Vec::new();
    for _ in 0..2 {
        let (_, _, made) = send(
            &f,
            json_request("POST", &uri, Some(("authorization", &bearer)), Value::Null),
        )
        .await;
        invites.push(made["invite"].as_str().unwrap().to_owned());
    }
    let (own, other) = (&invites[0], &invites[1]);
    let arrival = crate::tunnel::Arrival::guest_for_testing(f.party, crate::auth::token_hash(own));
    let through = |mut request: Request| {
        request.extensions_mut().insert(arrival.clone());
        request
    };
    let join = |invite: &str, name: &str| {
        json_request(
            "POST",
            "/api/v1/party/join",
            None,
            json!({"invite": invite, "name": name}),
        )
    };
    // Another invite through this peer is refused, and isn't spent.
    let (status, _, _) = send(&f, through(join(other, "Kim"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, kims) = send(&f, join(other, "Kim")).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _, sams) = send(&f, through(join(own, "Sam"))).await;
    assert_eq!(status, StatusCode::CREATED, "{sams}");
    // The peer carries Sam, who joined through it, and no one else.
    let party = |pass: &Value| {
        let auth = format!("Bearer {}", pass.as_str().unwrap());
        json_request(
            "GET",
            "/api/v1/party",
            Some(("authorization", &auth)),
            Value::Null,
        )
    };
    let (status, _, _) = send(&f, through(party(&sams["pass"]))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&f, through(party(&kims["pass"]))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = send(&f, party(&kims["pass"])).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_guest_hears_of_a_change_at_once_not_at_the_next_look() {
    let f = fixture(None).await;
    let (pass, _) = guest_in(&f, "Sam").await;
    let request = Request::get("/api/v1/party/events")
        .header(header::AUTHORIZATION, format!("Bearer {pass}"))
        .body(Body::empty())
        .unwrap();
    let mut body = f.app.clone().oneshot(request).await.unwrap().into_body();
    let next = async |body: &mut Body| loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event")
            .unwrap()
            .unwrap();
        if let Ok(data) = frame.into_data() {
            break String::from_utf8(data.to_vec()).unwrap();
        }
    };
    assert!(next(&mut body).await.contains("watch_party"));
    // Paused by the host just after a look: the next look is most of a second away.
    let asked = std::time::Instant::now();
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}", f.party);
    let pause = json!({"version": 1, "file_id": 1, "position_ms": 5000, "playing": false});
    let (status, _, _) = send(
        &f,
        json_request("PUT", &uri, Some(("authorization", &bearer)), pause),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let changed = next(&mut body).await;
    assert!(changed.contains(r#""playing":false"#), "{changed}");
    assert!(
        asked.elapsed() < Duration::from_millis(500),
        "heard {:?} after the change",
        asked.elapsed()
    );
}

#[tokio::test]
async fn a_guests_stream_says_why_it_ends_before_it_does() {
    let f = fixture(None).await;
    let (pass, _) = guest_in(&f, "Sam").await;
    let request = Request::get("/api/v1/party/events")
        .header(header::AUTHORIZATION, format!("Bearer {pass}"))
        .body(Body::empty())
        .unwrap();
    let mut body = f.app.clone().oneshot(request).await.unwrap().into_body();
    let next = async |body: &mut Body| loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event")
            .unwrap()
            .unwrap();
        if let Ok(data) = frame.into_data() {
            break String::from_utf8(data.to_vec()).unwrap();
        }
    };
    assert!(next(&mut body).await.contains("event: watch_party\n"));
    let sam: i64 = sqlx::query_scalar("SELECT id FROM watch_party_guests WHERE name = 'Sam'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/guests/{sam}", f.party);
    let (status, _, _) = send(
        &f,
        json_request(
            "DELETE",
            &uri,
            Some(("authorization", &bearer)),
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let why = next(&mut body).await;
    assert!(why.starts_with("event: watch_party_over\n"), "{why}");
    assert!(why.contains(r#"data: {"reason":"sent_away"}"#), "{why}");
    let last = next(&mut body).await;
    assert!(last.contains("event: watch_party\ndata: null"), "{last}");
}

#[tokio::test]
async fn a_guests_file_has_its_marks_chapters_and_previews_as_documented() {
    let f = fixture(None).await;
    let (pass, _) = guest_in(&f, "Sam").await;
    let auth = format!("Bearer {pass}");
    let (status, _, file) = send(
        &f,
        json_request(
            "GET",
            "/api/v1/party/file",
            Some(("authorization", &auth)),
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{file}");
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let documented: std::collections::BTreeSet<String> = spec["components"]["schemas"]["GuestFile"]
        ["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let keys: std::collections::BTreeSet<String> =
        file.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, documented);
    assert_eq!(file["chapters"], json!([]));
    assert_eq!(file["trickplay"], false);
    assert_eq!(file["segments"]["scanned"], false);
    assert_eq!(file["segments"]["intro"], Value::Null);
}

#[tokio::test]
async fn a_link_lets_in_as_many_as_its_maker_chose_and_the_party_shows_who_came_by_which() {
    let f = fixture(None).await;
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/invites", f.party);
    let auth = Some(("authorization", bearer.as_str()));
    let (status, _, _) = send(&f, json_request("POST", &uri, auth, json!({"people": 6}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, made) = send(&f, json_request("POST", &uri, auth, json!({"people": 2}))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["people"], 2);
    let invite = made["invite"].as_str().unwrap();
    for (name, wanted) in [
        ("Sam", StatusCode::CREATED),
        ("Kit", StatusCode::CREATED),
        ("Ash", StatusCode::NOT_FOUND),
    ] {
        let join = json!({"invite": invite, "name": name});
        let (status, _, _) = send(&f, json_request("POST", "/api/v1/party/join", None, join)).await;
        assert_eq!(status, wanted, "{name}");
    }
    let party = format!("/api/v1/watch-parties/{}", f.party);
    let (_, _, shown) = send(&f, json_request("GET", &party, auth, Value::Null)).await;
    let link = &shown["party"]["links"][0];
    assert_eq!(
        (&link["admits"], &link["admitted"], &link["open"]),
        (&json!(2), &json!(2), &json!(false))
    );
    let guests = shown["party"]["guests"].as_array().unwrap();
    assert_eq!(guests.len(), 2);
    assert!(guests.iter().all(|g| g["link"] == link["id"]));
}

// Adversarial review: edge cases found to fail on main.

#[tokio::test]
async fn a_guests_absurd_seek_leaves_the_party_working_for_the_household() {
    let f = fixture(None).await;
    let (pass, _) = guest_in(&f, "Sam").await;
    let guest = format!("Bearer {pass}");
    // The party plays (version 1); the guest seeks it to the end of time. Refusing that is
    // fine; taking it must leave the party working.
    let seek = json!({"version": 1, "position_ms": i64::MAX, "playing": true});
    let (status, _, body) = send(
        &f,
        json_request(
            "PUT",
            "/api/v1/party",
            Some(("authorization", &guest)),
            seek,
        ),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::BAD_REQUEST,
        "{status} {body}"
    );
    // Past the moment the seek starts playing.
    tokio::time::sleep(Duration::from_millis(
        crate::watch_party::START_LEAD_MS as u64 + 200,
    ))
    .await;
    let host = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/waiting", f.party);
    let (status, _, body) = send(
        &f,
        json_request(
            "PUT",
            &uri,
            Some(("authorization", &host)),
            json!({"waiting": true}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the host's player buffers: {body}");
}

#[tokio::test]
async fn an_invite_check_says_only_whether_a_link_still_lets_someone_in() {
    let f = fixture(None).await;
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/invites", f.party);
    let mut links = Vec::new();
    for _ in 0..3 {
        let (status, _, made) = send(
            &f,
            json_request("POST", &uri, Some(("authorization", &bearer)), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        links.push(made["invite"].as_str().unwrap().to_owned());
    }
    let check = |invite: String| {
        json_request(
            "POST",
            "/api/v1/party/invite-check",
            None,
            json!({ "invite": invite }),
        )
    };
    let (status, _, good) = send(&f, check(links[0].clone())).await;
    assert_eq!((status, good), (StatusCode::OK, json!({"usable": true})));
    // Asking spends nothing: the link still lets one in.
    let (status, _, again) = send(&f, check(links[0].clone())).await;
    assert_eq!((status, again), (StatusCode::OK, json!({"usable": true})));

    // Used, past its day, made up, or not even shaped like one: no, and nothing more.
    let join = json!({"invite": links[0], "name": "Sam"});
    let (status, _, _) = send(&f, json_request("POST", "/api/v1/party/join", None, join)).await;
    assert_eq!(status, StatusCode::CREATED);
    sqlx::query("UPDATE watch_party_invites SET expires_at = 0 WHERE invite_hash = ?")
        .bind(crate::auth::token_hash(&links[1]))
        .execute(&f.pool)
        .await
        .unwrap();
    let made_up = format!("mpi_{}", "0".repeat(64));
    for dead in [
        links[0].clone(),
        links[1].clone(),
        made_up,
        "nonsense".to_owned(),
    ] {
        let (status, _, answer) = send(&f, check(dead.clone())).await;
        assert_eq!(
            (status, answer),
            (StatusCode::OK, json!({"usable": false})),
            "{dead}"
        );
    }

    // The party ends: its last good link is no use either.
    let (status, _, _) = send(
        &f,
        json_request(
            "DELETE",
            &format!("/api/v1/watch-parties/{}", f.party),
            Some(("authorization", &bearer)),
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, ended) = send(&f, check(links[2].clone())).await;
    assert_eq!((status, ended), (StatusCode::OK, json!({"usable": false})));
}

/// A link's address opened as a browser opens it: the address alone, never the fragment.
async fn open_link(f: &Fixture, address: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder().uri(address).body(Body::empty()).unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn a_links_address_opens_only_while_it_can_let_someone_in_or_its_guest_is_in() {
    let f = fixture(None).await;
    let bearer = format!("Bearer {}", f.host);
    let uri = format!("/api/v1/watch-parties/{}/invites", f.party);
    let mut paths = Vec::new();
    for _ in 0..3 {
        let (status, _, made) = send(
            &f,
            json_request("POST", &uri, Some(("authorization", &bearer)), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let path = made["path"].as_str().unwrap().to_owned();
        let invite = made["invite"].as_str().unwrap().to_owned();
        // The address names the invite by a lookup; the secret is only after `#`.
        let (address, fragment) = path.split_once('#').unwrap();
        assert_eq!(fragment, format!("/guest/{invite}"));
        let lookup = address.strip_prefix("/g/").unwrap();
        assert_eq!(lookup.len(), 32);
        assert!(!invite.contains(lookup) && !lookup.contains(&invite[4..]));
        paths.push((address.to_owned(), invite));
    }
    let (status, headers, page) = open_link(&f, &paths[0].0).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(page.contains("<main"), "the page");

    // Used up, with its guest still in: it opens, for them to come back by.
    let join = json!({"invite": paths[0].1, "name": "Sam"});
    let (status, _, joined) =
        send(&f, json_request("POST", "/api/v1/party/join", None, join)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(open_link(&f, &paths[0].0).await.0, StatusCode::OK);
    // Their guest has left: nothing at all.
    let pass = format!("Bearer {}", joined["pass"].as_str().unwrap());
    let leave = json_request(
        "POST",
        "/api/v1/party/leave",
        Some(("authorization", &pass)),
        Value::Null,
    );
    assert!(send(&f, leave).await.0.is_success());
    // Past its day, or never made: nothing at all either.
    sqlx::query("UPDATE watch_party_invites SET expires_at = 0 WHERE invite_hash = ?")
        .bind(crate::auth::token_hash(&paths[1].1))
        .execute(&f.pool)
        .await
        .unwrap();
    let made_up = format!("/g/{}", "0".repeat(32));
    for dead in [
        paths[0].0.clone(),
        paths[1].0.clone(),
        made_up,
        "/g/x".into(),
    ] {
        let (status, headers, body) = open_link(&f, &dead).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{dead}");
        assert_eq!(body, "", "{dead}: nothing of what it was for");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    }
    // The party ends: its last good link opens nothing.
    assert_eq!(open_link(&f, &paths[2].0).await.0, StatusCode::OK);
    let end = json_request(
        "DELETE",
        &format!("/api/v1/watch-parties/{}", f.party),
        Some(("authorization", &bearer)),
        Value::Null,
    );
    assert_eq!(send(&f, end).await.0, StatusCode::NO_CONTENT);
    assert_eq!(open_link(&f, &paths[2].0).await.0, StatusCode::NOT_FOUND);
}
