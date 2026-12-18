//! Search by description answered by the local AI, with a tiny encoder of random weights: the
//! order it gives is checked against the encoder itself, not against what a real model would
//! find.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::local_ai::catalogue::Model;
use crate::local_ai::testing::{folder, tiny, turn_on};
use crate::local_ai::text::TextModel;
use crate::local_ai::vectors::{embed_library, from_blob};

struct Setup {
    pool: SqlitePool,
    app: Router,
    token: String,
    searcher: Arc<Searcher>,
    model: Model,
    dir: tempfile::TempDir,
}

/// Three movies matched on TMDB (two in one library), one not matched, one gone, and one in a
/// library the user can't see; the local AI on, with every matched title embedded.
async fn setup() -> Setup {
    let pool = crate::db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "alice", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'movies', 'movies', '/m'),
               (2, 'kept', 'movies', '/k');
           INSERT INTO tmdb_movies (tmdb_id, title, year, overview, genres, fetched_at) VALUES
               (10, 'A heist in space', 2001, 'A heist.', '["Science Fiction"]', 0),
               (20, 'Space', 1999, 'In space.', '["Drama"]', 0),
               (30, 'He is a heist', 2010, NULL, '[]', 0),
               (40, 'In a heist', 2012, NULL, '[]', 0);
           INSERT INTO movies (id, library_id, rel_path, parsed_title, parsed_year,
               seen_generation, match_status, match_tmdb_id, missing_since) VALUES
               (1, 1, 'Heist', 'Heist', 2001, 1, 'matched', 10, NULL),
               (2, 1, 'Space', 'Space', 1999, 1, 'matched', 20, NULL),
               (3, 1, 'He', 'He', 2010, 1, 'matched', 30, NULL),
               (4, 1, 'Ronin', 'Ronin', 1998, 1, 'unmatched', NULL, NULL),
               (5, 1, 'Gone', 'Gone', 2012, 1, 'matched', 40, 100),
               (6, 2, 'Hidden', 'Hidden', 2012, 1, 'matched', 40, NULL);
"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO user_access (user_id, all_libraries, max_age, updated_at) VALUES (?1, 0, NULL, 0);
         INSERT INTO user_libraries (user_id, library_id) VALUES (?1, 1)",
    )
    .bind(user.id)
    .execute(&pool)
    .await
    .unwrap();
    turn_on(&pool).await;
    let (dir, model) = folder();
    let (path, entry) = (dir.path().to_path_buf(), model);
    let load = move |threads| TextModel::load(&path, &entry, &tiny(), threads);
    let made = embed_library(&pool, &model, load, || false).await.unwrap();
    assert_eq!(made.made, 4);
    let searcher = Arc::new(Searcher::with(model, tiny));
    let app = routes_with(
        pool.clone(),
        None,
        Arc::default(),
        (
            Local {
                search: searcher.clone(),
                mixer: Arc::default(),
                sound: Arc::default(),
            },
            dir.path().to_path_buf(),
        ),
    );
    Setup {
        pool,
        app,
        token,
        searcher,
        model,
        dir,
    }
}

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

/// The ids of the movies the user may see, nearest `phrase` first, as the encoder itself
/// places them.
async fn expected(s: &Setup, phrase: &str) -> Vec<i64> {
    let encoder = TextModel::load(s.dir.path(), &s.model, &tiny(), 1).unwrap();
    let wanted = encoder.embed_phrase(phrase).unwrap();
    let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT m.id, v.vector FROM movies m JOIN tmdb_movie_vectors v ON v.tmdb_id = m.match_tmdb_id
         WHERE m.library_id = 1 AND m.missing_since IS NULL ORDER BY m.id",
    )
    .fetch_all(&s.pool)
    .await
    .unwrap();
    let mut near: Vec<(f32, i64)> = rows
        .into_iter()
        .map(|(id, blob)| {
            let v = from_blob(&blob).unwrap();
            (wanted.iter().zip(&v).map(|(a, b)| a * b).sum(), id)
        })
        .collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    near.into_iter().map(|(_, id)| id).collect()
}

#[tokio::test]
async fn the_nearest_titles_the_user_may_see_answer_with_nothing_sent() {
    let s = setup().await;
    let (status, about) = ask(&s.app, &s.token, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(about["enabled"], true);
    assert!(!s.searcher.holds().await);

    let query = json!({ "kind": "movies", "query": "a heist in space" });
    let (status, body) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ids: Vec<i64> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    // Not the unmatched movie, the one gone or the one in a library the user can't see.
    assert_eq!(ids, expected(&s, "a heist in space").await);
    assert_eq!(ids.len(), 3);
    assert_eq!(body["suggested"], json!([]));
    assert!(body["results"][0]["title"].is_string());
    assert!(s.searcher.holds().await);

    // Each search is kept, so search memory can learn what was opened after it.
    assert!(body["search"].is_i64());
}

#[tokio::test]
async fn openrouter_answers_when_chosen_and_a_bad_description_is_refused() {
    let s = setup().await;
    let empty = json!({ "kind": "movies", "query": "   " });
    let (status, _) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", empty).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_AI_SEARCH', 'openrouter', 0)")
        .execute(&s.pool)
        .await
        .unwrap();
    // OpenRouter isn't set up here, so nothing answers.
    let query = json!({ "kind": "movies", "query": "a heist in space" });
    let (status, _) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (_, about) = ask(&s.app, &s.token, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["enabled"], false);
}

#[tokio::test]
async fn a_missing_model_file_hands_search_back() {
    let s = setup().await;
    std::fs::remove_file(s.dir.path().join(s.model.files[1].name)).unwrap();
    let query = json!({ "kind": "movies", "query": "a heist in space" });
    let (status, _) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn what_the_description_asks_besides_its_subject_is_kept_to() {
    let s = setup().await;
    let ids = |body: &Value| -> Vec<i64> {
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect()
    };
    let query = json!({ "kind": "movies", "query": "a heist from the 90s" });
    let (status, body) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), [2]);

    let query = json!({ "kind": "movies", "query": "science fiction since 2000" });
    let (_, body) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(ids(&body), [1]);

    // Nothing fits, so nothing is found, rather than the nearest of the rest.
    let query = json!({ "kind": "movies", "query": "a heist before 1950" });
    let (status, body) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["results"], json!([]));
}

#[tokio::test]
async fn how_long_a_description_takes_here_is_noted() {
    let s = setup().await;
    let query = json!({ "kind": "movies", "query": "a heist in space" });
    let (status, _) = ask(&s.app, &s.token, "POST", "/api/v1/ai/search", query).await;
    assert_eq!(status, StatusCode::OK);
    let noted = crate::local_ai::timings::of(&s.pool, s.model.id)
        .await
        .unwrap();
    let search = noted
        .iter()
        .find(|t| t.task == crate::local_ai::timings::Task::Search)
        .unwrap();
    assert_eq!(search.items, 1);
}

/// Each feature says which engine answers it: search and picks here, the rest off, with no
/// OpenRouter and no other model's files.
#[tokio::test]
async fn the_features_the_local_ai_answers_say_so() {
    let s = setup().await;
    let (status, about) = ask(&s.app, &s.token, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let features = &about["features"];
    let stands = |key: &str| {
        (
            features[key]["available"].clone(),
            features[key]["engine"].clone(),
        )
    };
    for key in ["search", "picks"] {
        assert_eq!(stands(key), (json!(true), json!("local")), "{key}");
    }
    for key in ["music_search", "mixes", "sound_search", "speech_subtitles"] {
        assert_eq!(stands(key), (json!(false), Value::Null), "{key}");
    }

    // Picks handed to OpenRouter, which isn't set up: off, not the local AI's.
    sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, 'openrouter', 0)")
        .bind(crate::local_ai::taste::PICKS_SETTING)
        .execute(&s.pool)
        .await
        .unwrap();
    let (_, about) = ask(&s.app, &s.token, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["features"]["picks"]["available"], false);

    // The encoder gone, with no vectors from Melete's own to pick from: search and picks are
    // off, rather than said to be on and never answering.
    sqlx::query("DELETE FROM settings WHERE name = ?")
        .bind(crate::local_ai::taste::PICKS_SETTING)
        .execute(&s.pool)
        .await
        .unwrap();
    std::fs::remove_file(s.dir.path().join(s.model.files[1].name)).unwrap();
    let (_, about) = ask(&s.app, &s.token, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["enabled"], false);
    assert_eq!(about["features"]["search"]["available"], false);
    assert_eq!(about["features"]["picks"]["available"], false);
}
