use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// Two people, each with viewings begun at 100, 200 and 300 seconds and a sitting at 250.
async fn people() -> (SqlitePool, Router, [String; 2]) {
    let pool = crate::db::open_in_memory().await;
    let mut tokens = Vec::new();
    for name in ["alice", "bob"] {
        let user = auth::testing::user(&pool, name, name == "bob").await;
        for second in [100, 200, 300] {
            sqlx::query(
                "INSERT INTO watch_history (user_id, file_id, started_at, last_at, played_ms,
                     position_seconds, finished) VALUES (?1, 1, ?2, ?2, 0, 0, 0)",
            )
            .bind(user.id)
            .bind(second * 1000)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at,
                 last_at, read_ms, from_progression, progression, furthest)
             VALUES (?, 1, 1, '', 250000, 250000, 0, 0, 0, 0)",
        )
        .bind(user.id)
        .execute(&pool)
        .await
        .unwrap();
        let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
        tokens.push(token.unwrap().1);
    }
    let app = routes(pool.clone());
    (pool, app, tokens.try_into().unwrap())
}

async fn send(
    app: &Router,
    token: &str,
    (method, query): (&str, &str),
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(match query.strip_prefix("me/") {
            Some(elsewhere) => format!("/api/v1/me/{elsewhere}"),
            None => format!("/api/v1/me/history{query}"),
        })
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let said = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, said)
}

fn all_of_it(keeping: bool) -> Value {
    json!({ "keeping": keeping, "viewings": 3, "sittings": 1, "since": 100 })
}

#[tokio::test]
async fn each_person_turns_their_own_off_and_on() {
    let (_pool, app, [alice, bob]) = people().await;
    let show = ("GET", "");
    assert_eq!(send(&app, &alice, show, None).await.1, all_of_it(true));
    let off = Some(json!({ "keeping": false }));
    let (status, said) = send(&app, &alice, ("PUT", ""), off).await;
    assert_eq!((status, said), (StatusCode::OK, all_of_it(false)));
    assert_eq!(send(&app, &alice, show, None).await.1, all_of_it(false));
    assert_eq!(send(&app, &bob, show, None).await.1, all_of_it(true));
    let on = Some(json!({ "keeping": true }));
    assert_eq!(send(&app, &alice, ("PUT", ""), on).await.1, all_of_it(true));
}

#[tokio::test]
async fn a_range_or_all_of_ones_own_is_deleted() {
    let (_pool, app, [alice, bob]) = people().await;
    let range = send(&app, &alice, ("DELETE", "?from=200&to=300"), None).await;
    assert_eq!(range, (StatusCode::OK, json!({ "deleted": 2 })));
    let left = json!({ "keeping": true, "viewings": 2, "sittings": 0, "since": 100 });
    assert_eq!(send(&app, &alice, ("GET", ""), None).await.1, left);
    let all = send(&app, &alice, ("DELETE", "?all=true"), None).await;
    assert_eq!(all.1, json!({ "deleted": 2 }));
    let none = json!({ "keeping": true, "viewings": 0, "sittings": 0, "since": null });
    assert_eq!(send(&app, &alice, ("GET", ""), None).await.1, none);
    // An admin's is untouched, and theirs alone too.
    assert_eq!(send(&app, &bob, ("GET", ""), None).await.1, all_of_it(true));
}

#[tokio::test]
async fn a_question_that_isnt_clear_deletes_nothing() {
    let (_pool, app, [alice, _]) = people().await;
    for query in [
        "",
        "?all=false",
        "?all=true&from=1",
        "?from=300&to=200",
        "?from=200&to=200",
        "?form=200",
        "?all=true&form=200",
    ] {
        let (status, _) = send(&app, &alice, ("DELETE", query), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    assert_eq!(
        send(&app, &alice, ("GET", ""), None).await.1,
        all_of_it(true)
    );
}

/// The ids a page lists, and where the next one starts.
fn page(said: &Value) -> (Vec<i64>, Option<String>) {
    let items = said["items"].as_array().unwrap().iter();
    let next = said["next"].as_str().map(str::to_owned);
    (items.map(|i| i["id"].as_i64().unwrap()).collect(), next)
}

#[tokio::test]
async fn entries_come_newest_first_a_page_at_a_time() {
    let (pool, app, [alice, _]) = people().await;
    // One begun in the same moment as another.
    sqlx::query("UPDATE watch_history SET started_at = 200000 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let (_, said) = send(&app, &alice, ("GET", "/viewings?limit=2"), None).await;
    let (ids, next) = page(&said);
    assert_eq!(ids, [3, 2]);
    // Deleting the last one shown doesn't lose the place.
    let deleted = send(&app, &alice, ("DELETE", "/viewings/2"), None).await;
    assert_eq!(deleted.0, StatusCode::NO_CONTENT);
    let rest = format!("/viewings?limit=2&before={}", next.unwrap());
    let (_, said) = send(&app, &alice, ("GET", &rest), None).await;
    assert_eq!(page(&said), (vec![1], None));
    for query in [
        "?limit=0",
        "?limit=201",
        "?before=x",
        "?before=1",
        "?after=1-1",
    ] {
        for kind in ["viewings", "sittings"] {
            let asked = format!("/{kind}{query}");
            let (status, _) = send(&app, &alice, ("GET", &asked), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{asked}");
        }
    }
}

#[tokio::test]
async fn an_entry_is_only_its_owners_to_see_and_delete() {
    let (_pool, app, [alice, bob]) = people().await;
    for (kind, hers) in [("viewings", vec![3, 2, 1]), ("sittings", vec![1])] {
        let list = format!("/{kind}");
        let (_, said) = send(&app, &alice, ("GET", &list), None).await;
        assert_eq!(page(&said).0, hers);
        // Bob is an admin, and still can't.
        let one = format!("/{kind}/1");
        assert_eq!(
            send(&app, &bob, ("DELETE", &one), None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, &alice, ("DELETE", &one), None).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            send(&app, &alice, ("DELETE", &one), None).await.0,
            StatusCode::NOT_FOUND
        );
        let (status, _) = send(&app, "nobody", ("GET", &list), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let left = json!({ "keeping": true, "viewings": 2, "sittings": 0, "since": 200 });
    assert_eq!(send(&app, &alice, ("GET", ""), None).await.1, left);
    assert_eq!(send(&app, &bob, ("GET", ""), None).await.1, all_of_it(true));
}

/// What each entry says, as documented, and that a title out of reach isn't named.
#[tokio::test]
async fn entries_name_only_what_may_be_seen() {
    let (pool, app, [alice, _]) = people().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s'),
             (2, 'books', 'books', '/b');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'f', 'Ferry', 1);
         INSERT INTO book_works (id, key, title) VALUES (1, 'salt', 'Salt');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (1, 2, 's.epub', 'epub', 1, 1, 1, 1, 1, 1, 'Salt');
         UPDATE watch_history SET series_id = 1, season = 2, episode = 5, played_ms = 90000,
             finished = 1;
         UPDATE reading_history SET device = 'Reader', read_ms = 60000, progression = 0.5,
             furthest = 0.5;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let viewing = send(&app, &alice, ("GET", "/viewings"), None).await.1;
    assert_eq!(
        viewing["items"][0],
        json!({ "id": 3, "title": { "kind": "series", "id": 1,
        "title": "Ferry", "by": null, "year": null, "poster": null }, "season": 2, "episode": 5,
        "episode_end": null, "started_at": 300, "minutes": 1, "finished": true,
        "by_hand": false })
    );
    let sitting = send(&app, &alice, ("GET", "/sittings"), None).await.1;
    assert_eq!(
        sitting["items"][0],
        json!({ "id": 1, "title": { "kind": "book", "id": 1,
        "title": "Salt", "by": null, "year": null, "poster": null }, "device": "Reader",
        "started_at": 250, "minutes": 1, "from": 0.0, "to": 0.5 })
    );
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    for (said, schema) in [(&viewing, "OwnViewings"), (&sitting, "OwnSittings")] {
        let documented = &spec["components"]["schemas"][schema]["properties"];
        let fields = |of: &Value| of.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(said), fields(documented));
        let item = &documented["items"]["items"]["properties"];
        assert_eq!(fields(&said["items"][0]), fields(item));
    }
    let nothing = crate::access::Restriction {
        libraries: Some(vec![]),
        max_age: None,
    };
    let me: i64 = sqlx::query_scalar("SELECT user_id FROM watch_history WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    crate::access::set_restriction(&pool, me, Some(&nothing))
        .await
        .unwrap();
    let hidden = send(&app, &alice, ("GET", "/viewings"), None).await.1;
    let first = &hidden["items"][0];
    assert_eq!(
        (&first["title"], &first["episode"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(first["minutes"], 1);
}

/// A film, a series, and a book series of two with a book apart, each watched or read for ten
/// minutes by both people.
async fn with_titles() -> (SqlitePool, Router, [String; 2]) {
    let (pool, app, tokens) = people().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s'),
             (2, 'books', 'books', '/b'), (3, 'films', 'movies', '/f');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 3, 'o', 'One', 1);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'f', 'Ferry', 1);
         INSERT INTO book_series (id, key, name) VALUES (1, 'tide', 'Tide');
         INSERT INTO book_works (id, key, title, series_id) VALUES (1, 'a', 'Tide 1', 1),
             (2, 'b', 'Tide 2', 1), (3, 'c', 'Salt', NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             SELECT id, 2, key, 'epub', 1, 1, 1, 1, 1, id, title FROM book_works;
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (1, 3, 'o', 1, 1, 1, 1, 1);
         INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
             SELECT id, 1, 0, 1, 1 FROM users;
         DELETE FROM watch_history; DELETE FROM reading_history;
         INSERT INTO watch_history (user_id, file_id, movie_id, series_id, season, episode,
             started_at, last_at, played_ms, position_seconds, finished)
             SELECT id, 1, 1, NULL, NULL, NULL, 0, 0, 600000, 0, 1 FROM users
             UNION ALL SELECT id, 2, NULL, 1, 1, 1, 0, 0, 600000, 0, 1 FROM users;
         INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at, last_at,
             read_ms, from_progression, progression, furthest)
             SELECT u.id, w.id, w.id, '', 0, 0, 600000, 0, 1, 1 FROM users u, book_works w;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = app
        .merge(crate::api::watch_stats::routes(pool.clone()))
        .merge(crate::api::reading_stats::routes(pool.clone()))
        .merge(crate::api::rankings::routes(pool.clone(), false));
    (pool, app, tokens)
}

#[tokio::test]
async fn whats_left_out_counts_nowhere_until_its_let_back_in() {
    let (_pool, app, [alice, bob]) = with_titles().await;
    // Minutes of films, shows and reading, and films to rank.
    let figures = |token: String| {
        let app = app.clone();
        async move {
            let mut all = Vec::new();
            for (path, field) in [
                ("stats/watching?kind=movies", "minutes"),
                ("stats/watching?kind=shows", "minutes"),
                ("stats/reading", "minutes"),
                ("rankings/unranked?list=movies", "total"),
            ] {
                let (status, said) = send(&app, &token, ("GET", &format!("me/{path}")), None).await;
                assert_eq!(status, StatusCode::OK, "{path}");
                all.push(said[field].as_i64().unwrap());
            }
            all
        }
    };
    assert_eq!(figures(alice.clone()).await, [10, 10, 30, 1]);
    for (title, left) in [
        ("movie/1", [0, 10, 30, 0]),
        ("series/1", [0, 0, 30, 0]),
        ("book/3", [0, 0, 20, 0]),
        ("book_series/1", [0, 0, 0, 0]),
        // Again, which changes nothing.
        ("movie/1", [0, 0, 0, 0]),
    ] {
        let path = format!("/left-out/{title}");
        let (status, _) = send(&app, &alice, ("PUT", &path), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(figures(alice.clone()).await, left, "{title}");
    }
    let (_, out) = send(&app, &alice, ("GET", "/left-out"), None).await;
    let names: Vec<&str> = out["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"]["title"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Tide", "Salt", "Ferry", "One"]);
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let item = &spec["components"]["schemas"]["LeftOutTitles"]["properties"]["items"]["items"];
    let fields = |of: &Value| of.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&out["items"][0]), fields(&item["properties"]));
    // Its entries are still there, and still counted for someone else.
    assert_eq!(
        page(&send(&app, &alice, ("GET", "/viewings"), None).await.1)
            .0
            .len(),
        2
    );
    assert_eq!(figures(bob).await, [10, 10, 30, 1]);
    for title in ["movie/1", "series/1", "book/3", "book_series/1"] {
        let path = format!("/left-out/{title}");
        let (status, _) = send(&app, &alice, ("DELETE", &path), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    assert_eq!(figures(alice).await, [10, 10, 30, 1]);
}

#[tokio::test]
async fn only_a_title_one_may_see_is_left_out() {
    let (_pool, app, [alice, _]) = with_titles().await;
    for (title, wanted) in [
        ("movie/9", StatusCode::NOT_FOUND),
        ("album/1", StatusCode::BAD_REQUEST),
        ("person/1", StatusCode::BAD_REQUEST),
    ] {
        let path = format!("/left-out/{title}");
        assert_eq!(
            send(&app, &alice, ("PUT", &path), None).await.0,
            wanted,
            "{title}"
        );
    }
    let (status, _) = send(&app, "nobody", ("PUT", "/left-out/movie/1"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, out) = send(&app, &alice, ("GET", "/left-out"), None).await;
    assert_eq!(out, json!({ "items": [] }));
}

#[tokio::test]
async fn an_edition_leaves_out_its_book_or_a_comics_whole_series() {
    let (pool, app, [alice, _]) = with_titles().await;
    let mut comics = false;
    // A novel in a series, then the same one as a comic; the last is in no series.
    for (edition, wanted) in [(1, ("book", 1)), (2, ("book_series", 1)), (3, ("book", 3))] {
        if edition > 1 && !comics {
            sqlx::query("UPDATE libraries SET kind = 'comics' WHERE id = 2")
                .execute(&pool)
                .await
                .unwrap();
            comics = true;
        }
        let path = format!("/left-out/edition/{edition}");
        let (status, _) = send(&app, &alice, ("PUT", &path), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{edition}");
        let (_, out) = send(&app, &alice, ("GET", "/left-out"), None).await;
        let first = &out["items"][0];
        assert_eq!(
            (&first["kind"], &first["id"]),
            (&json!(wanted.0), &json!(wanted.1))
        );
    }
    for (method, path, wanted) in [
        ("PUT", "/left-out/edition/9", StatusCode::NOT_FOUND),
        // What it left out has an id of its own to be let back in by.
        ("DELETE", "/left-out/edition/1", StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(
            send(&app, &alice, (method, path), None).await.0,
            wanted,
            "{path}"
        );
    }
}
