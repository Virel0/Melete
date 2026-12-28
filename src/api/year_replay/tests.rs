use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

const DAY: i64 = 86_400;
/// The first moments of 2024 and 2025, UTC, in seconds.
const Y2024: i64 = 1_704_067_200;
const Y2025: i64 = 1_735_689_600;
/// 20:00 on 10 March 2025.
const EVENING: i64 = Y2025 + 68 * DAY + 20 * 3600;

/// Two films, a show and an anime; a manga of two volumes and a novel; three artists with an
/// album of one song each.
async fn library(pool: &SqlitePool) {
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'shows', 'shows', '/s', NULL), (2, 'anime', 'shows', '/a', 'anime'),
             (3, 'movies', 'movies', '/f', NULL), (4, 'books', 'books', '/b', NULL),
             (5, 'manga', 'comics', '/m', 'manga'), (6, 'music', 'music', '/n', NULL);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year, seen_generation)
             VALUES (1, 3, 'A', 'Quiet Orbit', 1999, 1), (2, 3, 'B', 'Second Moon', 2001, 1);
         INSERT INTO series (id, library_id, rel_path, parsed_title, parsed_year, seen_generation)
             VALUES (1, 1, 'S', 'Harbour Lights', 2020, 1), (2, 2, 'N', 'Lanterns', 2022, 1);
         INSERT INTO book_series (id, key, name) VALUES (1, 's', 'Ember Court');
         INSERT INTO book_works (id, key, title, series_id, series_number) VALUES
             (1, 'a', 'The Salt Road', NULL, NULL), (2, 'b', 'Ember Court 1', 1, '1'),
             (3, 'c', 'Ember Court 2', 1, '2');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
                 first_seen_generation, seen_generation, read_version, work_id, title, pages)
             VALUES (1, 4, 'a.epub', 'epub', 1, 1, 1, 1, 1, 1, 'The Salt Road', NULL),
                 (2, 5, 'b.cbz', 'cbz', 1, 1, 1, 1, 1, 2, 'Ember Court 1', 200),
                 (3, 5, 'c.cbz', 'cbz', 1, 1, 1, 1, 1, 3, 'Ember Court 2', 200);
         INSERT INTO music_artists (id, key, name) VALUES (1, 'name:low', 'Low Lanterns'),
             (2, 'name:mira', 'Mira'), (3, 'name:june', 'June');
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
                 seen_generation)
             VALUES (1, 6, 'k1', 'Tides', 1, 'Low Lanterns', 'a', 1),
                 (2, 6, 'k2', 'Glass', 2, 'Mira', 'b', 1), (3, 6, 'k3', 'Dust', 3, 'June', 'c', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, album_id, tagged, title, artist, genres,
                 duration_seconds)
             VALUES (1, 6, 'a/1', 1, 1, 1, 1, 1, 1, 'One', 'Low Lanterns', '[]', 600),
                 (2, 6, 'b/1', 1, 1, 1, 1, 2, 1, 'Two', 'Mira', '[]', 600),
                 (3, 6, 'c/1', 1, 1, 1, 1, 3, 1, 'Three', 'June', '[]', 600);
         INSERT INTO music_track_artists (track_id, position, artist_id, name) VALUES
             (1, 0, 1, 'Low Lanterns'), (2, 0, 2, 'Mira'), (3, 0, 3, 'June');"#,
    )
    .execute(pool)
    .await
    .unwrap();
}

struct Person {
    pool: SqlitePool,
    app: Router,
    id: i64,
    token: String,
}

/// A library, and one person with a token.
async fn someone() -> Person {
    let pool = crate::db::open_in_memory().await;
    library(&pool).await;
    let id = auth::testing::user(&pool, "alice", false).await.id;
    let token = auth::issue_token(&pool, id, TokenKind::Session, "t").await;
    Person {
        app: routes(pool.clone(), false),
        pool,
        id,
        token: token.unwrap().1,
    }
}

impl Person {
    /// Finished `(film, series)`, one of them, at `at`, in `minutes`.
    async fn saw(&self, (film, series): (i64, i64), episode: i64, at: i64, minutes: i64) {
        sqlx::query(
            "INSERT INTO watch_history (user_id, file_id, movie_id, series_id, season, episode,
                 started_at, last_at, played_ms, position_seconds, finished, by_hand)
             VALUES (?1, 99, nullif(?2, 0), nullif(?3, 0), iif(?3, 1, NULL), iif(?3, ?4, NULL),
                 ?5 * 1000, ?5 * 1000, ?6 * 60000, 0, 1, 0)",
        )
        .bind(self.id)
        .bind(film)
        .bind(series)
        .bind(episode)
        .bind(at)
        .bind(minutes)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// Read `edition` to its end in one sitting.
    async fn read(&self, edition: i64, at: i64, minutes: i64) {
        sqlx::query(
            "INSERT INTO reading_history (user_id, edition_id, work_id, device, started_at,
                 last_at, read_ms, from_progression, progression, furthest)
             SELECT ?1, id, work_id, '', ?3 * 1000, ?3 * 1000, ?4 * 60000, 0, 1, 1
             FROM book_editions WHERE id = ?2",
        )
        .bind(self.id)
        .bind(edition)
        .bind(at)
        .bind(minutes)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// Played all ten minutes of `track`.
    async fn heard(&self, track: i64, at: i64) {
        sqlx::query(
            "INSERT INTO music_plays (user_id, source, event_id, track_key, track_id, device,
                 started_at, ended_at, position_ms, completed, skipped)
             VALUES (?1, 'api', ?3, ?2, ?2, 'Laptop', ?3 * 1000, ?3 * 1000 + 600000, 600000, 1, 0)",
        )
        .bind(self.id)
        .bind(track)
        .bind(at)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    async fn liked(&self, list: &str, column: &str, title: i64, place: i64) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO rankings (user_id, list, {column}, feeling, place, ranked_at)
             VALUES (?, ?, ?, 'liked', ?, 0)"
        )))
        .bind(self.id)
        .bind(list)
        .bind(title)
        .bind(place)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    async fn try_ask(&self, query: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(format!("/api/v1/me/replay?{query}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .body(Body::empty())
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let said = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, said)
    }

    /// The story, checked against openapi.json.
    async fn ask(&self, query: &str) -> Value {
        let (status, said) = self.try_ask(query).await;
        assert_eq!(status, StatusCode::OK, "{said}");
        let spec: Value = serde_json::from_str(crate::api::OPENAPI).unwrap();
        fits(
            &spec,
            &spec["components"]["schemas"]["YearReplay"],
            &said,
            "",
        );
        said
    }

    /// Everything: 2 h of an anime in one evening, a film, two volumes and three songs, over
    /// three months.
    async fn full_year(&self) {
        for episode in 1..=5 {
            self.saw((0, 2), episode, EVENING + episode * 1500, 24)
                .await;
        }
        self.saw((1, 0), 0, EVENING + 40 * DAY, 100).await;
        self.read(2, EVENING + 41 * DAY, 40).await;
        self.read(3, EVENING + 42 * DAY, 50).await;
        for (track, plays) in [(1, 3), (2, 2), (3, 1)] {
            for play in 0..plays {
                self.heard(track, EVENING + (80 + track) * DAY + play * 700)
                    .await;
            }
        }
    }
}

/// `value` has the type and exactly the fields `schema` documents, all the way down.
fn fits(spec: &Value, schema: &Value, value: &Value, at: &str) {
    if let Some(name) = schema["$ref"].as_str() {
        let schema = spec.pointer(name.trim_start_matches('#')).unwrap();
        return fits(spec, schema, value, at);
    }
    if let Some(either) = schema["oneOf"].as_array().or(schema["anyOf"].as_array()) {
        let null = either.iter().any(|s| s["type"] == "null");
        assert!(null || !value.is_null(), "{at} is null");
        return match value {
            Value::Null => (),
            _ => fits(spec, &either[0], value, at),
        };
    }
    if let Some(allowed) = schema["enum"].as_array() {
        assert!(allowed.contains(value), "{at}: {value}");
        if schema["type"].is_null() {
            return;
        }
    }
    let is = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    let types = match &schema["type"] {
        Value::Array(types) => types.clone(),
        one => vec![one.clone()],
    };
    let number = is == "integer" && types.contains(&json!("number"));
    assert!(
        number || types.contains(&json!(is)),
        "{at} is {is}: {value}"
    );
    if let Some(items) = value.as_array() {
        let count = items.len() as u64;
        assert!(
            schema["minItems"].as_u64().is_none_or(|n| count >= n),
            "{at}"
        );
        assert!(
            schema["maxItems"].as_u64().is_none_or(|n| count <= n),
            "{at}"
        );
        for item in items {
            fits(spec, &schema["items"], item, &format!("{at}[]"));
        }
    }
    if let (Some(fields), Some(documented)) = (value.as_object(), schema["properties"].as_object())
    {
        let names = |of: &serde_json::Map<String, Value>| -> BTreeSet<String> {
            of.keys().cloned().collect()
        };
        assert_eq!(names(fields), names(documented), "{at}");
        for (name, value) in fields {
            fits(spec, &documented[name], value, &format!("{at}.{name}"));
        }
    }
}

fn names(titles: &Value) -> Vec<&str> {
    let titles = titles.as_array().unwrap().iter();
    titles
        .map(|t| {
            t["title"]["title"]
                .as_str()
                .or(t["title"].as_str())
                .unwrap()
        })
        .collect()
}

#[tokio::test]
async fn everything_is_told_as_one_story() {
    let me = someone().await;
    me.full_year().await;
    me.liked("anime", "series_id", 2, 1).await;
    me.liked("books", "book_series_id", 1, 1).await;
    me.liked("movies", "movie_id", 2, 1).await;
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(
        said["cards"],
        json!([
            "total", "guess", "top", "top_five", "music", "months", "hours", "surprise", "ranked",
            "summary"
        ]),
        "all but last year's, which there isn't"
    );
    assert_eq!(
        (&said["over"], &said["years"]),
        (&json!(true), &json!([2025]))
    );
    assert_eq!(
        (&said["total"]["minutes"], &said["total"]["days"]),
        (&json!(370), &json!(7))
    );
    assert_eq!(
        names(&said["ranked"]["titles"]),
        ["Lanterns", "Ember Court"],
        "the film ranked wasn't seen this year"
    );
    let best = said["summary"]["parts"].as_array().unwrap().iter();
    assert_eq!(
        best.map(|p| p["top"]["title"]["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Lanterns", "Quiet Orbit", "Ember Court", "Tides"]
    );
}

#[tokio::test]
async fn each_app_gets_its_own_part() {
    let me = someone().await;
    me.full_year().await;
    let watched = me.ask("year=2025&story=watching").await;
    assert_eq!(watched["total"]["minutes"], 220);
    assert_eq!(watched["music"], Value::Null);
    let read = me.ask("year=2025&story=reading").await;
    assert_eq!(read["total"]["minutes"], 90);
    assert_eq!(
        names(&json!([read["top"]])),
        ["Ember Court"],
        "both volumes, as one"
    );
    assert_eq!(read["top"]["finished"], 2);
    let heard = me.ask("year=2025&story=listening").await;
    assert_eq!(heard["total"]["minutes"], 60);
    assert_eq!(names(&heard["top_five"]), ["Tides", "Glass", "Dust"]);
    let artists = heard["music"]["top_artists"].as_array().unwrap();
    assert_eq!(artists[0]["artist"]["name"], "Low Lanterns");
    assert_eq!(artists[0]["plays"], 3);
}

#[tokio::test]
async fn the_guess_gives_nothing_away_and_needs_a_clear_answer() {
    let me = someone().await;
    me.saw((0, 1), 1, EVENING, 90).await;
    me.saw((1, 0), 0, EVENING + DAY, 60).await;
    me.saw((0, 2), 1, EVENING + 2 * DAY, 50).await;
    let said = me.ask("year=2025&story=watching").await;
    assert_eq!(
        names(&said["guess"]["titles"]),
        ["Harbour Lights", "Lanterns", "Quiet Orbit"]
    );
    assert_eq!(said["top"]["title"]["title"], "Harbour Lights");
    assert_eq!(said["top"]["last_on"], "2025-03-10");
    me.saw((1, 0), 0, EVENING + 3 * DAY, 30).await;
    let said = me.ask("year=2025&story=watching").await;
    assert_eq!(said["guess"], Value::Null, "two took as long");
    assert_eq!(
        said["top"]["title"]["title"], "Quiet Orbit",
        "the later one"
    );
}

#[tokio::test]
async fn too_little_is_no_story() {
    let me = someone().await;
    let none = me.ask("year=2025&story=everything").await;
    assert_eq!((&none["cards"], &none["years"]), (&json!([]), &json!([])));
    me.saw((1, 0), 0, EVENING, 59).await;
    let little = me.ask("year=2025&story=everything").await;
    assert_eq!(
        (&little["cards"], &little["total"]),
        (&json!([]), &Value::Null)
    );
    assert_eq!(little["years"], json!([2025]));
    me.saw((1, 0), 0, EVENING + DAY, 1).await;
    let hour = me.ask("year=2025&story=everything").await;
    assert_eq!(hour["cards"], json!(["total", "top", "summary"]));
    let year_after = me.ask("year=2026&story=everything").await;
    assert_eq!(year_after["cards"], json!([]));
}

#[tokio::test]
async fn a_year_is_compared_only_with_one_kept_from_its_start() {
    let me = someone().await;
    // Watching is on record from before 2024, music from during it, books from during 2025.
    me.saw((1, 0), 0, Y2024 - DAY, 10).await;
    me.saw((0, 1), 1, Y2024 + 50 * DAY, 100).await;
    me.saw((0, 1), 2, EVENING, 130).await;
    me.saw((2, 0), 0, EVENING + DAY, 90).await;
    me.heard(1, Y2024 + 60 * DAY).await;
    me.heard(1, EVENING + 2 * DAY).await;
    me.read(1, EVENING + 3 * DAY, 40).await;
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(
        said["last_year"]["parts"],
        json!([
            { "pastime": "movies", "minutes": 90, "last_minutes": 0 },
            { "pastime": "shows", "minutes": 130, "last_minutes": 100 },
        ]),
        "the biggest change first, films watched before 2024 count as kept with shows"
    );
    let since: Vec<(&Value, &Value)> = said["total"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (&p["pastime"], &p["since"]))
        .collect();
    assert_eq!(
        since,
        [
            (&json!("shows"), &Value::Null),
            (&json!("movies"), &Value::Null),
            (&json!("books"), &json!("2025-03-13")),
            (&json!("music"), &Value::Null),
        ]
    );
    assert_eq!(said["years"], json!([2023, 2024, 2025]));
}

#[test]
fn a_year_still_going_is_held_against_the_same_days() {
    let (before, from, to) = (0, 365, 730);
    assert_eq!(same_day((before, from, to), 1000), 365, "over: all of it");
    assert_eq!(same_day((before, from, to), 730), 365);
    assert_eq!(same_day((before, from, to), 465), 100);
    assert_eq!(same_day((before, from, to), 100), 0, "not begun: nothing");
}

#[tokio::test]
async fn the_year_turns_on_your_own_clock() {
    let me = someone().await;
    me.saw((1, 0), 0, Y2025 - 1800, 100).await;
    let utc = me.ask("year=2025&story=watching").await;
    assert_eq!(utc["cards"], json!([]));
    let east = me.ask("year=2025&story=watching&offset_minutes=60").await;
    assert_eq!(east["total"]["minutes"], 100);
    assert_eq!(east["top"]["last_on"], "2025-01-01");
    assert_eq!(east["years"], json!([2025]));
    // West until spring, by which the offset had long changed.
    let changes = format!("{}:60", Y2025 - 100 * DAY);
    let moved = format!("year=2025&story=watching&offset_minutes=-300&offset_changes={changes}");
    assert_eq!(me.ask(&moved).await["total"]["minutes"], 100);
}

#[tokio::test]
async fn hidden_and_left_out_titles_are_never_named() {
    let me = someone().await;
    me.full_year().await;
    me.liked("anime", "series_id", 2, 1).await;
    sqlx::query("INSERT INTO stats_left_out (user_id, movie_id, left_out_at) VALUES (?, 1, 0)")
        .bind(me.id)
        .execute(&me.pool)
        .await
        .unwrap();
    let no_anime = crate::access::Restriction {
        libraries: Some(vec![1, 3, 4, 5, 6]),
        max_age: None,
    };
    crate::access::set_restriction(&me.pool, me.id, Some(&no_anime))
        .await
        .unwrap();
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(
        said["total"]["minutes"], 270,
        "the film left out doesn't count"
    );
    let text = said.to_string();
    assert!(!text.contains("Lanterns\",\"year"), "{text}");
    assert!(!text.contains("Quiet Orbit"), "{text}");
    assert_eq!(said["ranked"], Value::Null);
    assert_eq!(
        said["surprise"],
        Value::Null,
        "its five episodes would name it"
    );
}

#[tokio::test]
async fn the_surprise_is_a_run_then_a_sitting_then_a_day() {
    let me = someone().await;
    // Seven quiet days and one that held far more.
    for day in 0..7 {
        me.saw((0, 1), day, EVENING + day * DAY, 10).await;
    }
    me.saw((1, 0), 0, EVENING + 9 * DAY, 90).await;
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(
        said["surprise"],
        json!({ "what": "busiest_day", "date": "2025-03-19", "amount": 90, "title": null })
    );
    assert_eq!(said["hours"]["fullest"], 20);
    me.read(1, EVENING + 20 * DAY, 75).await;
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(said["surprise"]["what"], "long_sitting");
    assert_eq!(said["surprise"]["title"]["title"], "The Salt Road");
    for episode in 10..14 {
        me.saw((0, 2), episode, EVENING + 30 * DAY + episode, 20)
            .await;
    }
    let said = me.ask("year=2025&story=everything").await;
    assert_eq!(
        (&said["surprise"]["what"], &said["surprise"]["amount"]),
        (&json!("episodes_in_a_day"), &json!(4))
    );
    assert_eq!(said["surprise"]["title"]["title"], "Lanterns");
}

#[tokio::test]
async fn only_your_own_year_and_only_as_asked() {
    let me = someone().await;
    me.full_year().await;
    let bob = auth::testing::user(&me.pool, "bob", true).await.id;
    let token = auth::issue_token(&me.pool, bob, TokenKind::Session, "t").await;
    let bob = Person {
        pool: me.pool.clone(),
        app: me.app.clone(),
        id: bob,
        token: token.unwrap().1,
    };
    assert_eq!(
        bob.ask("year=2025&story=everything").await["cards"],
        json!([])
    );
    for wrong in [
        "",
        "year=2025",
        "story=everything",
        "year=1999&story=everything",
        "year=2025&story=mine",
        "year=2025&story=everything&user=1",
        "year=2025&story=everything&offset_minutes=900",
    ] {
        assert_eq!(
            me.try_ask(wrong).await.0,
            StatusCode::BAD_REQUEST,
            "{wrong}"
        );
    }
}

#[tokio::test]
async fn the_listening_age_is_told_with_music_alone_and_needs_enough_of_it() {
    let me = someone().await;
    me.full_year().await;
    sqlx::query("UPDATE music_tracks SET year = 1978 + id")
        .execute(&me.pool)
        .await
        .unwrap();
    let few = me.ask("year=2025&story=listening").await;
    assert_eq!(
        few["listening_age"],
        Value::Null,
        "six plays of three songs"
    );
    sqlx::raw_sql(
        "INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist, year,
             duration_seconds)
         VALUES (4, 6, 'a/4', 1, 1, 1, 1, 1, 1, 'Four', 'Low Lanterns', 1982, 600),
             (5, 6, 'a/5', 1, 1, 1, 1, 1, 1, 'Five', 'Low Lanterns', 1983, 600)",
    )
    .execute(&me.pool)
    .await
    .unwrap();
    for play in 0..14 {
        me.heard(4 + play % 2, EVENING + 90 * DAY + play * 700)
            .await;
    }
    for story in ["everything", "listening"] {
        let said = me.ask(&format!("year=2025&story={story}")).await;
        let cards = said["cards"].as_array().unwrap();
        let at = |name: &str| cards.iter().position(|c| c == name);
        assert_eq!(at("listening_age"), at("music").map(|i| i + 1), "{cards:?}");
        let age = &said["listening_age"];
        assert_eq!(age["age"], 2025 - 1981 + 18);
        assert_eq!(age["top_songs"].as_array().unwrap().len(), 3);
    }
    let watched = me.ask("year=2025&story=watching").await;
    assert_eq!(watched["listening_age"], Value::Null);
}
