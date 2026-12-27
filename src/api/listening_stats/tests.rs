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
