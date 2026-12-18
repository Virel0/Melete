//! Book, audiobook and comic requests are listed and streamed only to a client that asks for
//! their kinds, so apps that know only films and music see what they always saw.

use std::collections::BTreeSet;

use super::*;

/// The fields a schema documents.
fn documented(spec: &Value, schema: &str) -> BTreeSet<String> {
    spec["components"]["schemas"][schema]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

fn fields(value: &Value) -> BTreeSet<String> {
    value.as_object().unwrap().keys().cloned().collect()
}

#[tokio::test]
async fn book_requests_are_listed_and_streamed_only_to_clients_asking_for_them() {
    let pool = db::open_in_memory().await;
    let alice = token(&pool, "alice", false).await;
    sqlx::raw_sql(
        "INSERT INTO requests (id, user_id, kind, tmdb_id, title, author, volumes, follow, manga,
             colour, state, created_at) VALUES
             (1, 1, 'movie', 603, 'The Matrix', NULL, NULL, NULL, NULL, NULL, 'requested', 0),
             (2, 1, 'book', NULL, 'Piranesi', 'Susanna Clarke', NULL, NULL, NULL, NULL,
              'requested', 1),
             (3, 1, 'comic', NULL, 'Frieren', NULL, '[\"1\",\"2\"]', 0, 1, 'colour',
              'requested', 2);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone(), None, Sources::default());
    let spec: Value = serde_json::from_str(include_str!("../../openapi.json")).unwrap();

    // Apps that know only films and music see what they always saw.
    let (_, page) = send(&app, "GET", "/api/v1/requests", &alice, None).await;
    assert_eq!(
        (&page["total"], &page["items"][0]["kind"]),
        (&json!(1), &json!("movie"))
    );
    assert_eq!(fields(&page["items"][0]), documented(&spec, "Request"));

    let (_, page) = send(
        &app,
        "GET",
        "/api/v1/requests?kinds=book,comic",
        &alice,
        None,
    )
    .await;
    let kinds: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["comic", "book"]);
    let comic = &page["items"][0];
    assert_eq!(fields(comic), documented(&spec, "BookRequest"));
    assert_eq!(
        (
            &comic["service"],
            &comic["volumes"],
            &comic["colour"],
            &comic["author"]
        ),
        (
            &json!("manga"),
            &json!(["1", "2"]),
            &json!("colour"),
            &Value::Null
        )
    );
    assert_eq!(page["items"][1]["service"], "books");
    let (status, _) = send(&app, "GET", "/api/v1/requests?kinds=poem", &alice, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, one) = send(&app, "GET", "/api/v1/requests/2", &alice, None).await;
    assert_eq!(one["author"], "Susanna Clarke", "one asked for by id");

    for (uri, kinds) in [
        ("/api/v1/requests/events", vec!["movie"]),
        (
            "/api/v1/requests/events?kinds=movie,book",
            vec!["book", "movie"],
        ),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {alice}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let first = response.into_body().frame().await.unwrap().unwrap();
        let first = String::from_utf8(first.into_data().unwrap().to_vec()).unwrap();
        let data = first
            .trim_start_matches("event: requests\ndata: ")
            .trim_end();
        let sent: Vec<Value> = serde_json::from_str(data).unwrap();
        let sent: Vec<&str> = sent.iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(sent, kinds, "{uri}");
    }
}

#[tokio::test]
async fn admin_health_counts_only_the_requests_apps_list() {
    let pool = db::open_in_memory().await;
    token(&pool, "alice", false).await;
    sqlx::raw_sql(
        "INSERT INTO requests (user_id, kind, tmdb_id, title, author, state, created_at) VALUES
             (1, 'movie', 603, 'The Matrix', NULL, 'requested', 0),
             (1, 'book', NULL, 'Piranesi', 'Susanna Clarke', 'requested', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let health = crate::admin_health::check(&pool).await.unwrap();
    let requests = health.areas.iter().find(|a| a.area == "requests").unwrap();
    let counts: Vec<i64> = requests
        .findings
        .iter()
        .filter(|f| f.code == "requests_waiting")
        .map(|f| f.count)
        .collect();
    assert_eq!(counts, [1]);
}

#[tokio::test]
async fn a_book_request_is_asked_for_on_its_own_route_and_approved_into_the_wanted_list() {
    let pool = db::open_in_memory().await;
    let (admin, alice) = (
        token(&pool, "admin", true).await,
        token(&pool, "alice", false).await,
    );
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES
             (1, 'books', 'books', '/b'), (4, 'more books', 'books', '/b2'),
             (3, 'comics', 'comics', '/c');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone(), None, Sources::default());
    let spec: Value = serde_json::from_str(include_str!("../../openapi.json")).unwrap();
    let ask = |token: &str, body: Value| {
        let (app, token) = (app.clone(), token.to_owned());
        async move { send(&app, "POST", "/api/v1/requests/books", &token, Some(body)).await }
    };
    let (status, book) = ask(
        &alice,
        json!({"kind": "book", "title": "Piranesi", "author": "Susanna Clarke"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{book}");
    assert_eq!(fields(&book), documented(&spec, "BookRequest"));
    assert_eq!(
        (&book["service"], &book["state"], &book["search_started"]),
        (&json!("books"), &json!("requested"), &json!(false))
    );
    let (status, said) = ask(&alice, json!({"kind": "book", "title": "Piranesi"})).await;
    assert_eq!(
        (status, said["error"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("a book is asked for with its author")
        )
    );
    let (status, _) = ask(
        &alice,
        json!({"kind": "book", "title": "A", "author": "B", "library_id": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only admins choose");

    // Two books libraries and none set: an admin chooses, and a video profile isn't a choice.
    let approve = format!("/api/v1/requests/{}/approve", book["id"]);
    let (status, said) = send(&app, "POST", &approve, &admin, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    let (status, _) = send(
        &app,
        "POST",
        &approve,
        &admin,
        Some(json!({"profile_id": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, approved) = send(
        &app,
        "POST",
        &approve,
        &admin,
        Some(json!({"library_id": 4})),
    )
    .await;
    assert_eq!(
        (status, &approved["state"]),
        (StatusCode::OK, &json!("approved"))
    );
    let placed: (i64, String) = sqlx::query_as("SELECT library_id, key FROM wanted_books")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(placed, (4, "name:susannaclarke\u{1f}piranesi".into()));

    // An admin's own comic is approved at once, in the only comics library.
    let (status, comic) = ask(
        &admin,
        json!({"kind": "comic", "title": "Frieren", "manga": true, "from_volume": "3"}),
    )
    .await;
    assert_eq!(
        (status, &comic["state"], &comic["service"], &comic["colour"]),
        (
            StatusCode::CREATED,
            &json!("approved"),
            &json!("manga"),
            &json!("either")
        )
    );
}

#[tokio::test]
async fn admins_set_where_book_requests_go_and_people_their_manga_colour() {
    let pool = db::open_in_memory().await;
    let (admin, alice) = (
        token(&pool, "admin", true).await,
        token(&pool, "alice", false).await,
    );
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES
             (1, 'books', 'books', '/b'), (2, 'audio', 'audiobooks', '/a'),
             (3, 'comics', 'comics', '/c'), (4, 'more books', 'books', '/b2');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone(), None, Sources::default())
        .merge(crate::api::reading::routes(pool.clone()))
        .merge(crate::api::wanted_books::routes(pool.clone()));
    let spec: Value = serde_json::from_str(include_str!("../../openapi.json")).unwrap();
    let set = |kind: &str, body: Value| {
        let (app, admin) = (app.clone(), admin.clone());
        let uri = format!("/api/v1/requests/settings/books/{kind}");
        async move { send(&app, "PUT", &uri, &admin, Some(body)).await.0 }
    };
    assert_eq!(
        set("books", json!({"library_id": 2})).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        set("books", json!({"colour": "colour"})).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        set("manga", json!({"colour": "sepia"})).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(set("poems", json!({})).await, StatusCode::NOT_FOUND);
    assert_eq!(set("books", json!({"library_id": 4})).await, StatusCode::OK);
    assert_eq!(
        set("manga", json!({"library_id": 3, "colour": "colour"})).await,
        StatusCode::OK
    );
    let (status, _) = send(&app, "GET", "/api/v1/requests/settings/books", &alice, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, settings) = send(&app, "GET", "/api/v1/requests/settings/books", &admin, None).await;
    assert_eq!(
        fields(&settings["defaults"][0]),
        documented(&spec, "BookRequestDefaults")
    );
    assert_eq!(
        settings["defaults"][0],
        json!({"kind": "books", "library_id": 4, "colour": null})
    );
    assert_eq!(
        settings["defaults"][3],
        json!({"kind": "manga", "library_id": 3, "colour": "colour"})
    );
    let (_, old) = send(&app, "GET", "/api/v1/requests/settings", &admin, None).await;
    assert_eq!(
        old["defaults"].as_array().unwrap().len(),
        4,
        "the others' as they were"
    );

    // Alice's own colour goes before the admins'.
    let ask = |title: &str| {
        let (app, alice) = (app.clone(), alice.clone());
        let body = json!({"kind": "comic", "title": title, "manga": true});
        async move {
            send(&app, "POST", "/api/v1/requests/books", &alice, Some(body))
                .await
                .1
        }
    };
    assert_eq!(ask("Berserk").await["colour"], "colour");
    let (_, mine) = send(&app, "GET", "/api/v1/me/reading", &alice, None).await;
    assert_eq!(mine, json!({"manga_colour": null}));
    let reading = |colour: &str| {
        let (app, alice) = (app.clone(), alice.clone());
        let body = json!({"manga_colour": colour});
        async move { send(&app, "PUT", "/api/v1/me/reading", &alice, Some(body)).await }
    };
    assert_eq!(reading("sepia").await.0, StatusCode::BAD_REQUEST);
    let (_, mine) = reading("black_and_white").await;
    assert_eq!(mine, json!({"manga_colour": "black_and_white"}));
    assert_eq!(fields(&mine), documented(&spec, "ReadingPreferences"));
    assert_eq!(ask("Vagabond").await["colour"], "black_and_white");

    // An admin's book goes where books go, and shows on the wanted list.
    let body = json!({"kind": "book", "title": "Piranesi", "author": "Susanna Clarke"});
    let (status, _) = send(&app, "POST", "/api/v1/requests/books", &admin, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, wanted) = send(&app, "GET", "/api/v1/wanted/books", &admin, None).await;
    assert_eq!(fields(&wanted[0]), documented(&spec, "WantedBook"));
    assert_eq!(
        (
            &wanted[0]["title"],
            &wanted[0]["library_id"],
            &wanted[0]["in_library"]
        ),
        (&json!("Piranesi"), &json!(4), &json!(false))
    );
    let uri = format!("/api/v1/wanted/books/{}", wanted[0]["id"]);
    let (status, _) = send(&app, "DELETE", &uri, &admin, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
