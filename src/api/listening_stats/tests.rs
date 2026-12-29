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

/// Songs 1 and 2 by Low Lanterns (one under a name since joined to it), 3 by Mira, and 4 by
/// June in a library of its own. Each is 200 seconds long.
async fn library(pool: &SqlitePool) {
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'music', 'music', '/m'),
             (2, 'other music', 'music', '/o');
         INSERT INTO music_artists (id, key, name, merged_into) VALUES
             (1, 'name:low lanterns', 'Low Lanterns', NULL), (2, 'name:lanterns', 'Lanterns', 1),
             (3, 'name:mira', 'Mira', NULL), (4, 'name:june', 'June', NULL),
             (5, 'name:guest', 'Guest', NULL);
         INSERT INTO music_albums (id, library_id, key, title, artist_id, artist_name, folder,
             seen_generation) VALUES (1, 1, 'k1', 'Album', 1, 'Low Lanterns', 'a', 1),
                 (2, 2, 'k2', 'Other', 4, 'June', 'b', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist, genres,
             duration_seconds) VALUES
                 (1, 1, 'a/1', 1, 1, 1, 1, 1, 1, 'One', 'Low Lanterns', '["Folk", "Jazz"]', 200),
                 (2, 1, 'a/2', 1, 1, 1, 1, 1, 1, 'Two', 'Lanterns', '["Folk"]', 200),
                 (3, 1, 'a/3', 1, 1, 1, 1, 1, 1, 'Three', 'Mira', '[]', 200),
                 (4, 2, 'b/1', 1, 1, 1, 1, 2, 1, 'Four', 'June', '["Pop"]', 200);
         INSERT INTO music_track_artists (track_id, position, artist_id, name) VALUES
             (1, 0, 1, 'Low Lanterns'), (2, 0, 2, 'Lanterns'), (3, 0, 3, 'Mira'),
             (3, 1, 5, 'Guest'), (4, 0, 4, 'June');"#,
    )
    .execute(pool)
    .await
    .unwrap();
}

/// One listen of `track` at `at`: two minutes and played, or one minute and skipped.
async fn hear(pool: &SqlitePool, user: i64, track: i64, at: i64, played: bool) {
    sqlx::query(
        "INSERT INTO music_plays (user_id, source, event_id, track_key, track_id, device,
             started_at, ended_at, position_ms, completed, skipped)
         VALUES (?1, 'api', ?2, ?3, ?3, 'Laptop', ?4 * 1000, ?4 * 1000 + 200000,
             CASE WHEN ?5 THEN 120000 ELSE 60000 END, ?5, NOT ?5)",
    )
    .bind(user)
    .bind(format!("{track}-{at}"))
    .bind(track)
    .bind(at)
    .bind(played)
    .execute(pool)
    .await
    .unwrap();
}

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
        .uri(format!("/api/v1/me/stats/listening?{query}"))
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

fn found(said: &Value) -> Vec<(&str, i64, &str)> {
    let new = said["top_new_artists"].as_array().unwrap().iter();
    new.map(|n| {
        (
            n["artist"]["name"].as_str().unwrap(),
            n["plays"].as_i64().unwrap(),
            n["first_played"].as_str().unwrap(),
        )
    })
    .collect()
}

#[tokio::test]
async fn time_counts_skips_and_genres_count_whole_songs() {
    let (pool, app, me, token) = someone().await;
    hear(&pool, me, 1, SATURDAY, true).await;
    hear(&pool, me, 2, SATURDAY + 300, false).await;
    let (status, said) = ask(&app, &token, "offset_minutes=300").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((&said["minutes"], &said["plays"]), (&json!(3), &json!(1)));
    assert_eq!(
        said["days"],
        json!([{ "date": "2027-06-06", "minutes": 3 }])
    );
    assert_eq!(said["week"][6][1], 3);
    assert_eq!(
        said["genres"],
        json!([
        { "name": "Folk", "minutes": 3 }, { "name": "Jazz", "minutes": 2 }])
    );
}

#[tokio::test]
async fn an_artist_is_new_only_when_first_played_in_the_period() {
    let (pool, app, me, token) = someone().await;
    // Known before, under the name since joined.
    hear(&pool, me, 2, SATURDAY - 9 * DAY, true).await;
    // Skipped before, which isn't knowing them.
    hear(&pool, me, 3, SATURDAY - 9 * DAY, false).await;
    hear(&pool, me, 1, SATURDAY, true).await;
    hear(&pool, me, 4, SATURDAY, true).await;
    hear(&pool, me, 3, SATURDAY + DAY, true).await;
    hear(&pool, me, 3, SATURDAY + 2 * DAY, true).await;
    let (_, said) = ask(&app, &token, &format!("from={SATURDAY}")).await;
    assert_eq!(said["new_artists"], 2);
    assert_eq!(
        found(&said),
        [("Mira", 2, "2027-06-06"), ("June", 1, "2027-06-05")]
    );
    assert_eq!(said["since"], "2027-05-27");
    let (_, all) = ask(&app, &token, "limit=1").await;
    assert_eq!(all["new_artists"], 3);
    assert_eq!(found(&all), [("Low Lanterns", 2, "2027-05-27")]);
}

#[tokio::test]
async fn its_yours_alone_and_what_you_cant_see_isnt_named() {
    let (pool, app, me, token) = someone().await;
    let admin = auth::testing::user(&pool, "bob", true).await;
    hear(&pool, admin.id, 1, SATURDAY, true).await;
    let (_, none) = ask(&app, &token, "").await;
    assert_eq!(
        (&none["minutes"], &none["since"]),
        (&json!(0), &Value::Null)
    );
    hear(&pool, me, 4, SATURDAY, true).await;
    let only_music = crate::access::Restriction {
        libraries: Some(vec![1]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, me, Some(&only_music))
        .await
        .unwrap();
    let (_, said) = ask(&app, &token, "").await;
    assert_eq!(
        (&said["minutes"], &said["new_artists"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(
        (&said["genres"], &said["top_new_artists"]),
        (&json!([]), &json!([]))
    );
    for query in ["form=5", "from=5&to=5", "limit=0", "offset_changes=x"] {
        assert_eq!(
            ask(&app, &token, query).await.0,
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    assert_eq!(ask(&app, "nobody", "").await.0, StatusCode::UNAUTHORIZED);
}

/// Every object in the answer has exactly the fields the contract gives it.
#[tokio::test]
async fn it_answers_as_documented() {
    let (pool, app, me, token) = someone().await;
    hear(&pool, me, 1, SATURDAY, true).await;
    let (_, said) = ask(&app, &token, "").await;
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let schemas = &spec["components"]["schemas"];
    let fields = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let stats = &schemas["ListeningStats"]["properties"];
    for (value, documented) in [
        (&said, stats),
        (&said["busiest_day"], &schemas["StatsDay"]["properties"]),
        (&said["months"][0], &stats["months"]["items"]["properties"]),
        (&said["genres"][0], &schemas["StatsShare"]["properties"]),
        (
            &said["top_new_artists"][0],
            &stats["top_new_artists"]["items"]["properties"],
        ),
        (
            &said["top_new_artists"][0]["artist"],
            &schemas["MusicArtist"]["properties"],
        ),
    ] {
        assert_eq!(fields(value), fields(documented));
    }
}

/// Sets when songs came out as tagged, and plays each five times.
async fn plays_of(pool: &SqlitePool, me: i64, songs: &[(i64, i64)]) {
    for &(id, year) in songs {
        sqlx::query(
            "INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
                 first_seen_generation, seen_generation, album_id, tagged, title, artist, year,
                 duration_seconds)
             VALUES (?1, 1, 'n/' || ?1, 1, 1, 1, 1, 1, 1, 'Song ' || ?1, 'Mira', ?2, 200)",
        )
        .bind(id)
        .bind(year)
        .execute(pool)
        .await
        .unwrap();
        for play in 0..5 {
            hear(pool, me, id, SATURDAY + id * 1000 + play, true).await;
        }
    }
}

#[tokio::test]
async fn the_listening_age_is_of_the_years_played_most() {
    let (pool, app, me, token) = someone().await;
    let songs = [(11, 1967), (12, 1968), (13, 1969), (14, 1970), (15, 1971)];
    plays_of(&pool, me, &songs).await;
    hear(&pool, me, 13, SATURDAY, true).await;
    let year = |y: i64| crate::stats::Clock::parse(0, None).unwrap().new_year(y) / 1000;
    let in_2027 = format!("from={}&to={}", year(2027), year(2028));
    let (_, said) = ask(&app, &token, &in_2027).await;
    let age = &said["listening_age"];
    // Not over yet when this runs before 2028, and then it's as of the year it runs in.
    let now = crate::stats::Clock::parse(0, None).unwrap();
    let as_of = now.year(crate::db::unix_now() * 1000).min(2027);
    assert_eq!(age["age"], as_of - 1969 + 18);
    assert_eq!(
        (&age["from_year"], &age["to_year"]),
        (&json!(1967), &json!(1971))
    );
    let named = age["top_songs"].as_array().unwrap().iter();
    assert_eq!(
        named
            .map(|s| (s["track"]["title"].as_str().unwrap(), &s["plays"]))
            .collect::<Vec<_>>(),
        [
            ("Song 13", &json!(6)),
            ("Song 15", &json!(5)),
            ("Song 14", &json!(5))
        ]
    );
    let spec: Value = serde_json::from_str(include_str!("../openapi.json")).unwrap();
    let documented = &spec["components"]["schemas"]["ListeningAge"]["properties"];
    assert_eq!(
        age.as_object().unwrap().keys().collect::<Vec<_>>(),
        documented
            .as_object()
            .unwrap()
            .keys()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    );
    // Someone else's plays, and a time without any, have none.
    let bob = auth::testing::user(&pool, "bob", true).await.id;
    let bobs = auth::issue_token(&pool, bob, TokenKind::Session, "t").await;
    let (_, none) = ask(&app, &bobs.unwrap().1, &in_2027).await;
    assert_eq!(none["listening_age"], Value::Null);
    let (_, before) = ask(&app, &token, &format!("to={}", year(2027))).await;
    assert_eq!(before["listening_age"], Value::Null);
}

#[tokio::test]
async fn a_reissue_counts_from_when_it_first_came_out_and_a_compilation_not_at_all() {
    let (pool, app, me, token) = someone().await;
    plays_of(
        &pool,
        me,
        &[(11, 2015), (12, 2015), (13, 2015), (14, 2015), (15, 2015)],
    )
    .await;
    let from = |said: &Value| said["listening_age"]["from_year"].clone();
    assert_eq!(from(&ask(&app, &token, "").await.1), 2013);
    sqlx::raw_sql(
        r#"INSERT INTO mb_releases (id, release_group_id, title, date, first_release_date,
               artist_credit, fetched_at) VALUES ('r', 'g', 'Album', '2015', '1977-02-04', '[]', 1);
           UPDATE music_albums SET match_release_id = 'r' WHERE id = 1;"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(from(&ask(&app, &token, "").await.1), 1975);
    // Known only as undated: as tagged.
    for (set, year) in [
        ("first_release_date = NULL", json!(2013)),
        ("first_release_date = ''", json!(2013)),
        ("secondary_types = '[\"Live\"]'", json!(2013)),
        ("secondary_types = '[\"Compilation\"]'", Value::Null),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE mb_releases SET {set}")))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(from(&ask(&app, &token, "").await.1), year, "{set}");
    }
}

#[tokio::test]
async fn songs_you_cant_see_count_toward_the_age_but_arent_named() {
    let (pool, app, me, token) = someone().await;
    plays_of(
        &pool,
        me,
        &[(11, 1990), (12, 1990), (13, 1990), (14, 1990), (15, 1990)],
    )
    .await;
    sqlx::query("UPDATE music_tracks SET library_id = 2 WHERE id > 11")
        .execute(&pool)
        .await
        .unwrap();
    let only_music = crate::access::Restriction {
        libraries: Some(vec![1]),
        max_age: None,
    };
    crate::access::set_restriction(&pool, me, Some(&only_music))
        .await
        .unwrap();
    let (_, said) = ask(&app, &token, "").await;
    let named = said["listening_age"]["top_songs"].as_array().unwrap();
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0]["track"]["title"], "Song 11");
}
