//! Search by sound, with CLAP's description encoder of random weights: each track's vector is
//! made from the description's own, so which tracks lie nearest is known whatever the weights.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::local_ai::catalogue::{Model, SOUND_ENCODER};
use crate::local_ai::testing::{description_folder, turn_on};
use crate::local_ai::vectors::to_blob;

/// The sound encoder whose vectors the tests keep.
const SOUND: Model = Model {
    id: "test-sound-1",
    ..SOUND_ENCODER
};

async fn ask(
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

/// Keeps `vector` as track `id`'s, by `model`, for its file of size 1.
async fn keep(pool: &SqlitePool, id: i64, model: &str, vector: &[f32]) {
    sqlx::query(
        "INSERT INTO music_track_sound_vectors (track_id, size, modified_at, model, vector,
             made_at) VALUES (?, 1, 1, ?, ?, 0)",
    )
    .bind(id)
    .bind(model)
    .bind(to_blob(vector))
    .execute(pool)
    .await
    .unwrap();
}

/// The ids of `body`'s results, in order.
fn ids(body: &Value) -> Vec<i64> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn the_tracks_nearest_a_description_that_the_user_may_see_answer() {
    let pool = crate::db::open_in_memory().await;
    let mut users = Vec::new();
    for name in ["alice", "bob"] {
        let user = crate::auth::testing::user(&pool, name, false).await;
        let kind = crate::auth::TokenKind::Session;
        let (_, token) = crate::auth::issue_token(&pool, user.id, kind, "t")
            .await
            .unwrap();
        users.push((user.id, token));
    }
    let (alice, bob) = (users[0].1.clone(), users[1].1.clone());
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES
             (1, 'music', 'music', '/m'), (2, 'private', 'music', '/p');
         INSERT INTO music_albums (id, library_id, key, title, artist_name, folder,
             seen_generation) VALUES (1, 1, 'k', 'Album', 'Artist', 'a', 1),
             (2, 2, 'p', 'Private', 'Artist', 'p', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, genres,
             missing_since) VALUES
             (1, 1, 'a/1', 1, 1, 1, 1, 1, 1, 'Nearest', '[]', NULL),
             (2, 1, 'a/2', 1, 1, 1, 1, 1, 1, 'Farthest', '[]', NULL),
             (3, 1, 'a/3', 1, 1, 1, 1, 1, 1, 'Between', '[]', NULL),
             (4, 2, 'p/4', 1, 1, 1, 1, 2, 1, 'Hidden', '[]', NULL),
             (5, 1, 'a/5', 2, 1, 1, 1, 1, 1, 'Changed since', '[]', NULL),
             (6, 1, 'a/6', 1, 1, 1, 1, 1, 1, 'Gone', '[]', 9),
             (7, 1, 'a/7', 1, 1, 1, 1, 1, 1, 'Other model', '[]', NULL),
             (8, 1, 'a/8', 1, 1, 1, 1, 1, 1, 'Not read yet', '[]', NULL);
         INSERT INTO user_access (user_id, all_libraries, max_age, updated_at)
             SELECT id, 0, NULL, 0 FROM users WHERE username = 'bob';
         INSERT INTO user_libraries (user_id, library_id)
             SELECT id, 1 FROM users WHERE username = 'bob';",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (dir, description) = description_folder();
    let phrase = "a slow, sad piano piece";
    let searcher = Arc::new(SoundSearcher::with(description, SOUND));
    let local = Local {
        sound: searcher.clone(),
        ..Local::default()
    };
    // Bob has used every AI search this hour.
    let recent: Arc<Searches> = Arc::default();
    let now = std::time::Instant::now();
    recent
        .lock()
        .unwrap()
        .insert(users[1].0, vec![now; SEARCHES_PER_HOUR].into());
    let app = routes_with(
        pool.clone(),
        None,
        recent,
        (local, dir.path().to_path_buf()),
    );
    let query = json!({ "query": phrase });
    let uri = "/api/v1/ai/music/sound-search";

    // Off until the local AI and search by sound are both on.
    let (_, about) = ask(&app, &bob, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["sound_search"], false);
    let (status, _) = ask(&app, &bob, "POST", uri, query.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    turn_on(&pool).await;
    let (status, _) = ask(&app, &bob, "POST", uri, query.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at)
         VALUES ('MELETE_LOCAL_AI_SOUND_SEARCH', 'on', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, about) = ask(&app, &bob, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["sound_search"], true);
    // Nothing is loaded until it's needed.
    assert!(!searcher.holds().await);

    // A description is a vector of 512 numbers, of unit length, the same each time.
    let wanted = searcher.describe(&pool, dir.path(), phrase).await.unwrap();
    assert!(searcher.holds().await);
    assert_eq!(wanted.len(), 512);
    let length = wanted.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!((length - 1.0).abs() < 1e-4, "{length}");
    let again = searcher.describe(&pool, dir.path(), phrase).await.unwrap();
    assert_eq!(again, wanted);
    let other = searcher
        .describe(&pool, dir.path(), "loud drums")
        .await
        .unwrap();
    assert_ne!(other, wanted);

    let opposite: Vec<f32> = wanted.iter().map(|x| -x).collect();
    let mut between = vec![0.0_f32; wanted.len()];
    between[0] = 1.0;
    for (id, vector) in [(1, &wanted), (2, &opposite), (3, &between), (4, &wanted)] {
        keep(&pool, id, SOUND.id, vector).await;
    }
    for id in [5, 6] {
        keep(&pool, id, SOUND.id, &wanted).await;
    }
    keep(&pool, 7, "another-sound-1", &wanted).await;

    // Bob's searches this hour are used up, but a search here isn't counted.
    let (status, body) = ask(&app, &bob, "POST", uri, query.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Not the hidden track, one changed since it was read, one gone, one read by another
    // model or one not read yet.
    assert_eq!(ids(&body), [1, 3, 2]);
    let spec: Value = serde_json::from_str(crate::api::OPENAPI).unwrap();
    let fields = |schema: &str| -> Vec<String> {
        let mut names: Vec<String> = spec["components"]["schemas"][schema]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    };
    let keys = |value: &Value| -> Vec<String> {
        let mut names: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        names.sort();
        names
    };
    assert_eq!(keys(&body), fields("AiSoundSearch"));
    assert_eq!(keys(&body["results"][0]), fields("MusicTrack"));
    assert_eq!(keys(&about), fields("AiAbout"));
    assert_eq!(body["results"][0]["title"], "Nearest");

    // Alice sees every library.
    let (_, body) = ask(&app, &alice, "POST", uri, query.clone()).await;
    assert_eq!(ids(&body), [1, 4, 3, 2]);

    // A bad description is refused.
    let (status, _) = ask(&app, &bob, "POST", uri, json!({ "query": "  " })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // How long a description takes here is noted for the admin page.
    let noted = crate::local_ai::timings::of(&pool, description.id)
        .await
        .unwrap();
    assert_eq!(noted.len(), 1);

    // Without the description encoder's files, it doesn't answer.
    std::fs::remove_file(dir.path().join(description.files[1].name)).unwrap();
    let (status, _) = ask(&app, &bob, "POST", uri, query).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}
