use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

/// 2027-06-05 20:00 UTC, a Saturday, in seconds.
const SATURDAY: i64 = 1_812_225_600;
const DAY: i64 = 86_400;

/// Film A (matched, a director who also acts in it), Film B (unmatched) and an anime film;
/// Show, Wanted Anime (among the shows) and Anime (in the anime library).
async fn library(pool: &SqlitePool) {
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'shows', 'shows', '/s', NULL), (2, 'anime', 'shows', '/a', 'anime'),
             (3, 'movies', 'movies', '/m', NULL), (4, 'anime films', 'movies', '/f', 'anime');
         INSERT INTO tmdb_movies (tmdb_id, title, year, genres, companies, poster_path, fetched_at)
             VALUES (603, 'Film A', 1999, '["Action", "Drama"]', '["Studio One"]', '/a.jpg', 0);
         INSERT INTO tmdb_series (tmdb_id, name, year, genres, companies, fetched_at)
             VALUES (603, 'Show', 2020, '["Drama"]', '["Network"]', 0);
         INSERT INTO tmdb_people (id, name) VALUES (1, 'Dana Reed'), (2, 'Dana Reed'), (3, 'Eli');
         INSERT INTO tmdb_credits (movie_tmdb_id, series_tmdb_id, person_id, role, character, job,
             position) VALUES (603, NULL, 1, 'crew', NULL, 'Director', 0),
             (603, NULL, 1, 'cast', 'One', NULL, 0), (603, NULL, 1, 'cast', 'Two', NULL, 1),
             (603, NULL, 2, 'cast', 'Three', NULL, 2), (NULL, 603, 3, 'cast', 'Four', NULL, 0);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year, seen_generation,
             match_status, match_tmdb_id, missing_since) VALUES
             (1, 3, 'Film A', 'film a', 1999, 1, 'matched', 603, NULL),
             (2, 3, 'Film B', 'Film B', 2001, 1, NULL, NULL, 5),
             (3, 4, 'Anime Film', 'Anime Film', 2004, 1, NULL, NULL, NULL);
         INSERT INTO series (id, library_id, rel_path, parsed_title, parsed_year, seen_generation,
             match_status, match_tmdb_id) VALUES
             (1, 1, 'Show', 'Show', NULL, 1, 'matched', 603),
             (2, 1, 'Wanted Anime', 'Wanted Anime', 2010, 1, NULL, NULL),
             (3, 2, 'Anime', 'Anime', 2022, 1, NULL, NULL);
         INSERT INTO wanted_series (tvdb_id, title, monitored, series_type, source, added_at,
             series_id) VALUES (1, 'Wanted Anime', 1, 'anime', 'manual', 0, 2);"#,
    )
    .execute(pool)
    .await
    .unwrap();
}

/// One viewing: of a movie, or episodes of a series.
#[derive(Clone, Copy)]
struct Seen {
    movie: Option<i64>,
    episode: Option<(i64, i64, i64)>,
    at: i64,
    minutes: i64,
    finished: bool,
    by_hand: bool,
}

const FILM: Seen = Seen {
    movie: Some(1),
    episode: None,
    at: SATURDAY,
    minutes: 120,
    finished: true,
    by_hand: false,
};

fn episode(series: i64, first: i64, last: i64, at: i64) -> Seen {
    Seen {
        movie: None,
        episode: Some((series, first, last)),
        at,
        minutes: 24,
        ..FILM
    }
}

async fn saw(pool: &SqlitePool, user: i64, seen: Seen) {
    sqlx::query(
        "INSERT INTO watch_history (user_id, file_id, movie_id, series_id, season, episode,
             episode_end, started_at, last_at, played_ms, position_seconds, finished, by_hand,
             audio_language)
         VALUES (?1, 99, ?2, ?3, CASE WHEN ?3 IS NULL THEN NULL ELSE 1 END, ?4, ?5, ?6 * 1000,
             ?6 * 1000, ?7 * 60000, 0, ?8, ?9, 'ja')",
    )
    .bind(user)
    .bind(seen.movie)
    .bind(seen.episode.map(|e| e.0))
    .bind(seen.episode.map(|e| e.1))
    .bind(seen.episode.filter(|e| e.2 > e.1).map(|e| e.2))
    .bind(seen.at)
    .bind(seen.minutes)
    .bind(seen.finished)
    .bind(seen.by_hand)
    .execute(pool)
    .await
    .unwrap();
}

/// A library, and one person with a token.
async fn someone() -> (SqlitePool, Router, i64, String) {
    let pool = crate::db::open_in_memory().await;
    library(&pool).await;
    let user = auth::testing::user(&pool, "alice", false).await;
    let token = auth::issue_token(&pool, user.id, TokenKind::Session, "t").await;
    let app = routes(pool.clone());
    (pool, app, user.id, token.unwrap().1)
}

async fn ask(app: &Router, token: &str, query: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(format!("/api/v1/me/stats/watching?{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn names(list: &Value) -> Vec<(&str, i64)> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap(), s["minutes"].as_i64().unwrap()))
        .collect()
}

#[tokio::test]
async fn each_viewing_counts_under_one_kind() {
    let (pool, app, me, token) = someone().await;
    for seen in [
        FILM,
        Seen {
            movie: Some(3),
            minutes: 100,
            ..FILM
        },
        episode(1, 1, 1, SATURDAY),
        episode(2, 1, 1, SATURDAY),
        episode(3, 1, 1, SATURDAY),
    ] {
        saw(&pool, me, seen).await;
    }
    for (kind, minutes, titles) in [("movies", 120, 1), ("shows", 24, 1), ("anime", 148, 3)] {
        let (status, said) = ask(&app, &token, &format!("kind={kind}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (&said["minutes"], &said["titles"]),
            (&json!(minutes), &json!(titles))
        );
    }
}

#[tokio::test]
async fn a_film_is_named_with_what_its_made_of() {
    let (pool, app, me, token) = someone().await;
    saw(&pool, me, FILM).await;
    // Its file is gone, but it was still watched.
    saw(
        &pool,
        me,
        Seen {
            movie: Some(2),
            minutes: 30,
            finished: false,
            ..FILM
        },
    )
    .await;
    let (_, said) = ask(&app, &token, "kind=movies").await;
    assert_eq!(
        said["top_titles"][0],
        json!({
            "title": { "kind": "movie", "id": 1, "title": "Film A", "year": 1999,
                "poster": "/api/v1/artwork/w342/a.jpg" },
            "minutes": 120, "finished": 1,
        })
    );
    assert_eq!(said["top_titles"][1]["title"]["title"], "Film B");
    assert_eq!(
        (&said["started"], &said["finished"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(names(&said["genres"]), [("Action", 120), ("Drama", 120)]);
    assert_eq!(names(&said["studios"]), [("Studio One", 120)]);
    // Two parts are one film's time; two people of one name stay two; a series with the same
    // TMDB number lends it nobody.
    assert_eq!(names(&said["directors"]), [("Dana Reed", 120)]);
    assert_eq!(
        names(&said["cast"]),
        [("Dana Reed", 120), ("Dana Reed", 120)]
    );
    assert_eq!(
        said["decades"],
        json!([
        { "decade": 1990, "minutes": 120 }, { "decade": 2000, "minutes": 30 }])
    );
    assert_eq!(names(&said["audio"]), [("ja", 150)]);
}

#[tokio::test]
async fn a_period_holds_what_began_in_it_and_knows_what_was_seen_before() {
    let (pool, app, me, token) = someone().await;
    saw(
        &pool,
        me,
        Seen {
            at: SATURDAY - 40 * DAY,
            ..FILM
        },
    )
    .await;
    saw(&pool, me, FILM).await;
    saw(
        &pool,
        me,
        Seen {
            at: SATURDAY + DAY,
            ..FILM
        },
    )
    .await;
    let period = format!("kind=movies&from={SATURDAY}&to={}", SATURDAY + DAY);
    let (_, said) = ask(&app, &token, &period).await;
    assert_eq!((&said["minutes"], &said["again"]), (&json!(120), &json!(1)));
    let (_, first) = ask(&app, &token, &format!("kind=movies&to={SATURDAY}")).await;
    assert_eq!(
        (&first["minutes"], &first["again"]),
        (&json!(120), &json!(0))
    );
    let (_, all) = ask(&app, &token, "kind=movies").await;
    assert_eq!((&all["finished"], &all["again"]), (&json!(1), &json!(1)));
    assert_eq!(
        all["months"],
        json!([
        { "month": "2027-04", "minutes": 120 }, { "month": "2027-06", "minutes": 240 }])
    );
}

#[tokio::test]
async fn times_are_on_the_viewers_clock() {
    let (pool, app, me, token) = someone().await;
    saw(&pool, me, FILM).await;
    let (_, utc) = ask(&app, &token, "kind=movies").await;
    assert_eq!(
        utc["busiest_day"],
        json!({ "date": "2027-06-05", "minutes": 120 })
    );
    assert_eq!(utc["week"][5][20], 120);
    let changes = format!("offset_minutes=0&offset_changes={}:300", SATURDAY - DAY);
    let (_, east) = ask(&app, &token, &format!("kind=movies&{changes}")).await;
    assert_eq!(
        east["days"],
        json!([{ "date": "2027-06-06", "minutes": 120 }])
    );
    assert_eq!(east["week"][6][1], 120);
}

#[tokio::test]
async fn a_run_counts_episodes_and_not_marks_made_by_hand() {
    let (pool, app, me, token) = someone().await;
    // Three episodes in two files, one of them seen twice.
    for (first, last) in [(1, 1), (2, 3), (1, 1)] {
        saw(&pool, me, episode(1, first, last, SATURDAY)).await;
    }
    for n in 10..20 {
        let marked = Seen {
            minutes: 0,
            by_hand: true,
            ..episode(1, n, n, SATURDAY + DAY)
        };
        saw(&pool, me, marked).await;
    }
    let (_, said) = ask(&app, &token, "kind=shows").await;
    let run = &said["longest_run"];
    assert_eq!(
        (&run["date"], &run["episodes"]),
        (&json!("2027-06-05"), &json!(3))
    );
    assert_eq!(run["title"]["kind"], "series");
    assert_eq!((&said["finished"], &said["again"]), (&json!(13), &json!(1)));
    assert_eq!(said["minutes"], 72);
    assert_eq!(said["days"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_title_out_of_reach_counts_but_isnt_named() {
    let (pool, app, me, token) = someone().await;
    saw(&pool, me, FILM).await;
    saw(&pool, me, episode(1, 1, 2, SATURDAY)).await;
    sqlx::raw_sql("INSERT INTO libraries (id, name, kind, path) VALUES (9, 'x', 'movies', '/x')")
        .execute(&pool)
        .await
        .unwrap();
    let only_x = crate::access::Restriction {
        libraries: Some(vec![9]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, me, Some(&only_x))
        .await
        .unwrap();
    let (_, film) = ask(&app, &token, "kind=movies").await;
    assert_eq!(
        (&film["minutes"], &film["titles"]),
        (&json!(120), &json!(1))
    );
    for list in [
        "top_titles",
        "genres",
        "studios",
        "directors",
        "cast",
        "decades",
    ] {
        assert_eq!(film[list], json!([]), "{list}");
    }
    let (_, show) = ask(&app, &token, "kind=shows").await;
    assert_eq!(
        (&show["finished"], &show["longest_run"]),
        (&json!(2), &Value::Null)
    );
}

#[tokio::test]
async fn its_yours_alone_and_unclear_questions_are_refused() {
    let (pool, app, _, token) = someone().await;
    let admin = auth::testing::user(&pool, "bob", true).await;
    saw(&pool, admin.id, FILM).await;
    let (_, said) = ask(&app, &token, "kind=movies").await;
    assert_eq!(
        (&said["minutes"], &said["busiest_day"]),
        (&json!(0), &Value::Null)
    );
    for query in [
        "",
        "kind=music",
        "kind=movies&form=5",
        "kind=movies&user_id=2",
        "kind=movies&from=5&to=5",
        "kind=movies&limit=0",
        "kind=movies&limit=51",
        "kind=movies&offset_minutes=900",
        "kind=movies&offset_changes=nonsense",
    ] {
        assert_eq!(
            ask(&app, &token, query).await.0,
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    assert_eq!(
        ask(&app, "nobody", "kind=movies").await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// Every object in the answer has exactly the fields the contract gives it.
#[tokio::test]
async fn it_answers_as_documented() {
    let (pool, app, me, token) = someone().await;
    saw(&pool, me, episode(1, 1, 2, SATURDAY)).await;
    let (_, said) = ask(&app, &token, "kind=shows").await;
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schemas = &spec["components"]["schemas"];
    let fields = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let stats = &schemas["WatchStats"]["properties"];
    for (value, documented) in [
        (&said, stats),
        (&said["busiest_day"], &schemas["StatsDay"]["properties"]),
        (&said["months"][0], &stats["months"]["items"]["properties"]),
        (&said["genres"][0], &schemas["StatsShare"]["properties"]),
        (
            &said["decades"][0],
            &stats["decades"]["items"]["properties"],
        ),
        (&said["longest_run"], &stats["longest_run"]["properties"]),
        (
            &said["top_titles"][0],
            &stats["top_titles"]["items"]["properties"],
        ),
        (
            &said["top_titles"][0]["title"],
            &schemas["WatchStatsTitle"]["properties"],
        ),
    ] {
        assert_eq!(fields(value), fields(documented));
    }
}
