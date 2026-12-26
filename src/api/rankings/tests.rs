use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// Films 1 to 5 in a films library and 7 in an anime one, series 1 there and 2 among shows, a
/// manga of two volumes and a book, and an album.
async fn library(pool: &SqlitePool) {
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'films', 'movies', '/f', NULL), (2, 'anime films', 'movies', '/af', 'anime'),
             (3, 'shows', 'shows', '/s', NULL), (4, 'anime', 'shows', '/a', 'anime'),
             (5, 'books', 'books', '/b', NULL), (6, 'music', 'music', '/m', NULL);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year,
             seen_generation) VALUES
             (1, 1, '1', 'One', 2001, 1), (2, 1, '2', 'Two', 2002, 1),
             (3, 1, '3', 'Three', 2003, 1), (4, 1, '4', 'Four', 2004, 1),
             (5, 1, '5', 'Five', 2005, 1), (7, 2, '7', 'Seven', 2007, 1);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation) VALUES
             (1, 4, '1', 'Kites', 1), (2, 3, '2', 'Ferry', 1);
         INSERT INTO book_series (id, key, name) VALUES (1, 'low tide', 'Low Tide');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'low tide 2', 'Low Tide 2', 1, '2', 2), (2, 'low tide 1', 'Low Tide 1', 1, '1', 1),
             (3, 'salt', 'Salt', NULL, NULL, NULL);
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title, cover) VALUES
                 (1, 5, 'lt2.cbz', 'cbz', 1, 1, 1, 1, 1, 1, 'Low Tide 2', '1.jpg'),
                 (2, 5, 'lt1.cbz', 'cbz', 1, 1, 1, 1, 1, 2, 'Low Tide 1', '1.jpg'),
                 (3, 5, 'salt.epub', 'epub', 1, 1, 1, 1, 1, 3, 'Salt', NULL);
         INSERT INTO book_people (id, key, name) VALUES (1, 'mira vale', 'Mira Vale');
         INSERT INTO book_credits (edition_id, person_id, role, position) VALUES
             (3, 1, 'author', 0);
         INSERT INTO music_artists (id, key, name) VALUES (1, 'name:june', 'June');
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, year,
             folder, seen_generation) VALUES (1, 6, 'k', 'Harbour', 1, 'June', 1999, 'h', 1);"#,
    )
    .execute(pool)
    .await
    .unwrap();
}

struct Person {
    app: Router,
    id: i64,
    token: String,
}

impl Person {
    async fn new(pool: &SqlitePool, name: &str) -> Person {
        let user = auth::testing::user(pool, name, false).await;
        let token = auth::issue_token(pool, user.id, TokenKind::Session, "t").await;
        Person {
            app: routes(pool.clone(), false),
            id: user.id,
            token: token.unwrap().1,
        }
    }

    async fn send(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/v1/me/rankings{path}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Ranks a title, answering as someone who likes it more than those `worse` names.
    async fn rank(&self, path: &str, feeling: &str, worse: &[&str]) -> Value {
        let mut answers = Vec::new();
        loop {
            let said = json!({ "feeling": feeling, "answers": answers });
            let (status, next) = self.send("POST", path, said).await;
            assert_eq!(status, StatusCode::OK, "{next}");
            if next["question"].is_null() {
                return next["ranked"].clone();
            }
            let than = next["question"]["title"]["title"].as_str().unwrap();
            let prefer = if worse.contains(&than) {
                "this"
            } else {
                "that"
            };
            answers.push(json!({ "than": next["question"]["than"], "prefer": prefer }));
        }
    }

    /// The titles in a list, best first.
    async fn order(&self, list: &str) -> Vec<String> {
        let (status, said) = self
            .send("GET", &format!("?list={list}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK);
        let items = said["items"].as_array().unwrap();
        for (index, item) in items.iter().enumerate() {
            assert_eq!(item["place"], index + 1);
        }
        let title = |i: &Value| i["title"]["title"].as_str().unwrap().to_owned();
        items.iter().map(title).collect()
    }
}

async fn setup() -> (SqlitePool, Person) {
    let pool = crate::db::open_in_memory().await;
    library(&pool).await;
    let alice = Person::new(&pool, "alice").await;
    (pool, alice)
}

#[tokio::test]
async fn the_answers_put_a_title_in_its_place_and_ranking_again_moves_it() {
    let (_pool, alice) = setup().await;
    assert_eq!(alice.rank("/movie/1", "liked", &[]).await["score"], 10.0);
    alice.rank("/movie/2", "liked", &["One"]).await;
    alice.rank("/movie/3", "liked", &["One"]).await;
    alice.rank("/movie/4", "disliked", &[]).await;
    let five = alice.rank("/movie/5", "fine", &[]).await;
    assert_eq!((&five["place"], &five["tier"]), (&json!(4), &json!("B")));
    assert_eq!(
        alice.order("movies").await,
        ["Two", "Three", "One", "Five", "Four"]
    );
    let one = alice.rank("/movie/1", "liked", &["Two", "Three"]).await;
    assert_eq!((&one["place"], &one["id"]), (&json!(1), &json!(1)));
    alice.rank("/movie/2", "disliked", &["Four"]).await;
    assert_eq!(
        alice.order("movies").await,
        ["One", "Three", "Five", "Two", "Four"]
    );
    let (status, _) = alice.send("DELETE", "/movie/3", Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(alice.order("movies").await, ["One", "Five", "Two", "Four"]);
}

#[tokio::test]
async fn each_kind_of_title_has_its_list() {
    let (_pool, alice) = setup().await;
    for path in [
        "/movie/7",
        "/series/1",
        "/series/2",
        "/book/3",
        "/book_series/1",
        "/album/1",
    ] {
        alice.rank(path, "liked", &[]).await;
    }
    assert_eq!(alice.order("anime").await, ["Seven", "Kites"]);
    assert_eq!(alice.order("shows").await, ["Ferry"]);
    assert_eq!(alice.order("movies").await, [""; 0]);
    let (_, books) = alice.send("GET", "?list=books", Value::Null).await;
    assert_eq!(
        books["items"][0]["title"],
        json!({ "kind": "book", "id": 3, "title": "Salt",
        "by": "Mira Vale", "year": null, "poster": null })
    );
    assert_eq!(
        books["items"][1]["title"],
        json!({ "kind": "book_series", "id": 1,
        "title": "Low Tide", "by": null, "year": null,
        "poster": "/api/v1/books/editions/2/cover.jpg" })
    );
    let (_, albums) = alice.send("GET", "?list=albums", Value::Null).await;
    assert_eq!(
        albums["items"][0]["title"],
        json!({ "kind": "album", "id": 1,
        "title": "Harbour", "by": "June", "year": 1999, "poster": null })
    );
}

#[tokio::test]
async fn a_hidden_title_keeps_its_place_and_is_never_asked_about() {
    let (pool, alice) = setup().await;
    alice.rank("/movie/1", "liked", &[]).await;
    alice.rank("/movie/2", "liked", &["One"]).await;
    alice.rank("/movie/3", "liked", &["One"]).await;
    // Three, between the two, moves to a library alice can't open.
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (9, 'more', 'movies', '/x');
         UPDATE movies SET library_id = 9 WHERE id = 3",
    )
    .execute(&pool)
    .await
    .unwrap();
    let limits = |libraries| crate::access::Restriction {
        libraries: Some(libraries),
        max_age: None,
    };
    let set = |to| {
        let pool = pool.clone();
        async move {
            crate::access::set_restriction(&pool, alice.id, to)
                .await
                .unwrap()
        }
    };
    let films_only = limits(vec![1]);
    set(Some(&films_only)).await;
    assert_eq!(alice.order("movies").await, ["Two", "One"]);
    let (status, _) = alice
        .send("POST", "/movie/3", json!({ "feeling": "liked" }))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // `rank` fails on a question about Three, whose name it wouldn't be given.
    alice.rank("/movie/4", "liked", &["One"]).await;
    assert_eq!(alice.order("movies").await, ["Two", "Four", "One"]);
    set(None).await;
    assert_eq!(alice.order("movies").await, ["Two", "Four", "Three", "One"]);
}

#[tokio::test]
async fn rankings_are_ones_own_and_answers_must_fit() {
    let (pool, alice) = setup().await;
    let bob = Person::new(&pool, "bob").await;
    let hers = alice.rank("/movie/1", "liked", &[]).await;
    assert_eq!(bob.order("movies").await, [""; 0]);
    bob.rank("/movie/2", "liked", &[]).await;
    bob.send("DELETE", "/movie/1", Value::Null).await;
    assert_eq!(alice.order("movies").await, ["One"]);
    // Another's ranking, or an answer to a list that has changed, settles nothing.
    let said = json!({ "feeling": "liked",
        "answers": [{ "than": hers["id"], "prefer": "this" }] });
    let (status, _) = bob.send("POST", "/movie/3", said).await;
    assert_eq!(status, StatusCode::CONFLICT);
    for (path, said, wanted) in [
        (
            "/movie/99",
            json!({ "feeling": "liked" }),
            StatusCode::NOT_FOUND,
        ),
        (
            "/person/1",
            json!({ "feeling": "liked" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/movie/3",
            json!({ "feeling": "liked", "answers": vec![
            json!({ "than": 1, "prefer": "this" }); 65] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/movie/3",
            json!({ "feeling": "great" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        assert_eq!(bob.send("POST", path, said).await.0, wanted, "{path}");
    }
    assert_eq!(
        bob.send("GET", "?list=games", Value::Null).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(bob.order("movies").await, ["Two"]);
    let nobody = Person {
        token: "nobody".into(),
        ..bob
    };
    assert_eq!(
        nobody.send("GET", "?list=movies", Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn an_account_takes_its_rankings_along() {
    let (pool, alice) = setup().await;
    alice.rank("/movie/1", "liked", &[]).await;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM rankings")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Watched films, episodes, books and plays, each list's rule on its own.
#[tokio::test]
async fn whats_finished_waits_until_its_ranked() {
    let (pool, alice) = setup().await;
    let bob = Person::new(&pool, "bob").await;
    let me = alice.id;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r#"INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             series_id, season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, '1', 1, 1, 1, NULL, NULL, NULL, 1, 1),
             (2, 1, '2', 1, 1, 2, NULL, NULL, NULL, 1, 1),
             (7, 2, '7', 1, 1, 7, NULL, NULL, NULL, 1, 1),
             (10, 4, 'k0', 1, 1, NULL, 1, 0, 1, 1, 1), (11, 4, 'k1', 1, 1, NULL, 1, 1, 1, 1, 1),
             (12, 4, 'k2', 1, 1, NULL, 1, 1, 2, 1, 1), (13, 4, 'k2 b', 1, 1, NULL, 1, 1, 2, 1, 1),
             (21, 3, 'f1', 1, 1, NULL, 2, 1, 1, 1, 1), (22, 3, 'f2', 1, 1, NULL, 2, 1, 2, 1, 1);
         INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
             VALUES ({me}, 1, 0, 1, 100), ({me}, 2, 60, 0, 200), ({me}, 7, 0, 1, 300),
                 ({me}, 11, 0, 1, 400), ({me}, 13, 0, 1, 500), ({me}, 21, 0, 1, 600);
         INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES ({me}, 3, 'a', 0, 0.96, 700000), ({me}, 2, 'a', 0, 0.1, 800000);
         INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at, last_at,
             read_ms, from_progression, progression, furthest) VALUES
             ({me}, 2, 2, '', 0, 750000, 1, 0, 1, 1);
         UPDATE libraries SET kind = 'comics' WHERE id = 5;
         UPDATE book_editions SET pages = 20;
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist) VALUES
             (1, 6, 'h/1', 1, 1, 1, 1, 1, 1, 'A', 'June'), (2, 6, 'h/2', 1, 1, 1, 1, 1, 1, 'B', 'June');
         INSERT INTO music_plays (user_id, source, event_id, track_key, track_id, device,
             started_at, ended_at, position_ms, completed, skipped) VALUES
             ({me}, 'api', 'x', 'x', 1, '', 900000, 1, 1, 1, 0);"#
    )))
    .execute(&pool)
    .await
    .unwrap();
    let ask = |list: &'static str| {
        let alice = &alice;
        async move {
            let path = format!("/unranked?list={list}");
            let (status, said) = alice.send("GET", &path, Value::Null).await;
            assert_eq!(status, StatusCode::OK, "{said}");
            let items = said["items"].as_array().unwrap().clone();
            assert_eq!(said["total"], items.len());
            let each = |i: &Value| {
                let title = i["title"]["title"].as_str().unwrap().to_owned();
                (title, i["finished_at"].as_i64().unwrap())
            };
            items.iter().map(each).collect::<Vec<(String, i64)>>()
        }
    };
    let is = |title: &str, at: i64| (title.to_owned(), at);
    assert_eq!(ask("movies").await, [is("One", 100)]);
    // An unwatched special, and a second copy of an episode, don't matter.
    assert_eq!(ask("anime").await, [is("Kites", 500), is("Seven", 300)]);
    assert_eq!(ask("shows").await, []);
    // The first volume, finished and opened again, isn't its whole series.
    assert_eq!(ask("books").await, [is("Salt", 700)]);
    assert_eq!(ask("albums").await, []);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
             VALUES ({me}, 22, 0, 1, 1000);
         INSERT INTO book_progress (user_id, edition_id, href, progression, total_progression,
             updated_at) VALUES ({me}, 1, 'a', 0, 0.93, 1100000);
         INSERT INTO music_plays (user_id, source, event_id, track_key, track_id, device,
             started_at, ended_at, position_ms, completed, skipped) VALUES
             ({me}, 'api', 'y', 'y', 2, '', 1200000, 1, 1, 1, 0);"
    )))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(ask("shows").await, [is("Ferry", 1000)]);
    // On the last of its 20 pages.
    assert_eq!(ask("books").await, [is("Low Tide", 1100), is("Salt", 700)]);
    assert_eq!(ask("albums").await, [is("Harbour", 1200)]);
    alice.rank("/book_series/1", "liked", &[]).await;
    assert_eq!(ask("books").await, [is("Salt", 700)]);
    let (_, one) = alice
        .send("GET", "/unranked?list=anime&limit=1", Value::Null)
        .await;
    assert_eq!(
        (&one["total"], one["items"].as_array().unwrap().len()),
        (&json!(2), 1)
    );
    let (_, none) = bob.send("GET", "/unranked?list=anime", Value::Null).await;
    assert_eq!(none["total"], 0);
    let (status, _) = alice
        .send("GET", "/unranked?list=anime&limit=0", Value::Null)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let documented = &spec["components"]["schemas"]["UnrankedList"];
    let fields = |of: &Value| of.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&one), fields(&documented["properties"]));
    let item = &documented["properties"]["items"]["items"]["properties"];
    assert_eq!(fields(&one["items"][0]), fields(item));
}

/// Every object in the answers has exactly the fields the contract gives it.
#[tokio::test]
async fn it_answers_as_documented() {
    let (_pool, alice) = setup().await;
    alice.rank("/movie/1", "liked", &[]).await;
    let (_, asked) = alice
        .send("POST", "/movie/2", json!({ "feeling": "liked" }))
        .await;
    let (_, list) = alice.send("GET", "?list=movies", Value::Null).await;
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schemas = &spec["components"]["schemas"];
    let fields = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let question = &schemas["RankingQuestion"]["properties"];
    for (value, documented) in [
        (&list, &schemas["RankingList"]["properties"]),
        (&list["items"][0], &schemas["Ranking"]["properties"]),
        (
            &list["items"][0]["title"],
            &schemas["RankedTitle"]["properties"],
        ),
        (&asked, &schemas["RankingStep"]["properties"]),
        (&asked["question"], question),
        (
            &asked["question"]["title"],
            &schemas["RankedTitle"]["properties"],
        ),
    ] {
        assert_eq!(fields(value), fields(documented));
    }
}
