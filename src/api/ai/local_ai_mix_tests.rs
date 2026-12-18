//! Mixes from a mood made by the local AI, with a tiny encoder and an untrained head of random
//! weights: the answer is checked against the models themselves, not against what trained ones
//! would read. An untrained head scores genres by the plain likeness of the vectors, so a genre
//! named exactly as the description is always its likeliest.

use axum::body::Body;
use axum::http::Request;
use burn::tensor::Device;
use helicon_models::MixRules;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::ai::fake;
use crate::aoide::smart::Rules;
use crate::local_ai::catalogue::Model;
use crate::local_ai::mix::{self, Mixer};
use crate::local_ai::testing::{folder, model_of, tiny, turn_on};
use crate::local_ai::text::TextModel;

const HEAD: &str = "test-head-1.bpk";

struct Setup {
    pool: SqlitePool,
    app: Router,
    alice: String,
    bob: String,
    fake: fake::Fake,
    encoder: Model,
    dir: tempfile::TempDir,
}

/// Two music libraries, the second hidden from bob; the local AI on with a tiny encoder and
/// head; OpenRouter (a fake) set up when `openrouter`, answering with one rule.
async fn setup(openrouter: bool) -> Setup {
    let pool = crate::db::open_in_memory().await;
    let mut tokens = Vec::new();
    for name in ["alice", "bob"] {
        let user = crate::auth::testing::user(&pool, name, false).await;
        let kind = crate::auth::TokenKind::Session;
        let token = crate::auth::issue_token(&pool, user.id, kind, "t").await;
        tokens.push(token.unwrap().1);
    }
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES
               (1, 'music', 'music', '/m'), (2, 'private', 'music', '/p');
           INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
               first_seen_generation, seen_generation, tagged, title, genres,
               missing_since) VALUES
               (1, 1, 'a', 1, 1, 1, 1, 1, 'Paranoid Android', '["Rock", "Art Rock"]', NULL),
               (2, 1, 'b', 1, 1, 1, 1, 1, 'So What', '["Jazz", "rock"]', NULL),
               (3, 1, 'c', 1, 1, 1, 1, 1, 'Gone', '["Gone Genre"]', 5),
               (4, 2, 'd', 1, 1, 1, 1, 1, 'Secret', '["space"]', NULL);
           INSERT INTO user_access (user_id, all_libraries, max_age, updated_at)
               SELECT id, 0, NULL, 0 FROM users WHERE username = 'bob';
           INSERT INTO user_libraries (user_id, library_id)
               SELECT id, 1 FROM users WHERE username = 'bob';"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    turn_on(&pool).await;
    let (dir, encoder) = folder();
    let head = dir.path().join(HEAD);
    MixRules::init(tiny().hidden_size, &Device::flex())
        .save(&head)
        .unwrap();
    let head = model_of(&[(HEAD, &std::fs::read(head).unwrap())]);
    let (fake, api) = fake::start().await;
    *fake.content.lock().unwrap() = r#"{"match": "all", "limit": 30, "names": [],
        "rules": [{"field": "genre", "op": "is", "value": "Rock"}]}"#
        .into();
    let client = openrouter.then(|| Arc::new(fake::client(&api)));
    let local = Local {
        search: Arc::new(Searcher::with(encoder, tiny)),
        mixer: Arc::new(Mixer::with(head)),
        sound: Arc::default(),
    };
    let app = routes_with(
        pool.clone(),
        client,
        Arc::default(),
        (local, dir.path().to_path_buf()),
    );
    let bob = tokens.pop().unwrap();
    Setup {
        pool,
        app,
        alice: tokens.pop().unwrap(),
        bob,
        fake,
        encoder,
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

async fn mix(s: &Setup, token: &str, description: &str) -> (StatusCode, Value) {
    let body = json!({ "description": description });
    ask(&s.app, token, "POST", "/api/v1/ai/music/mix", body).await
}

async fn set(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query(
        "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (name) DO UPDATE SET value = excluded.value",
    )
    .bind(name)
    .bind(value)
    .execute(pool)
    .await
    .unwrap();
}

/// The mix the encoder and head themselves make of `description` over `genres`.
fn expected(s: &Setup, description: &str, genres: &[&str]) -> Value {
    let encoder = TextModel::load(s.dir.path(), &s.encoder, &tiny(), 1).unwrap();
    let mut texts = vec![description.to_owned()];
    texts.extend(genres.iter().map(|g| (*g).to_owned()));
    let vectors = encoder.embed_plain(&texts).unwrap();
    let device = Device::flex();
    let weights = std::fs::read(s.dir.path().join(HEAD)).unwrap();
    let head = MixRules::load(tiny().hidden_size, weights, &device).unwrap();
    let names: Vec<&[f32]> = vectors[1..].iter().map(Vec::as_slice).collect();
    let reading = head.read(&vectors[0], &names, &device).unwrap();
    let names: Vec<String> = texts[1..].to_vec();
    let made = mix::rules(&mix::asked(&reading.wish, &names), description);
    json!({ "names": [], "rules": made.rules, "rejected": made.rejected })
}

/// The genres a mix's rules name.
fn genres_of(body: &Value) -> Vec<String> {
    body["rules"]["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["field"] == "genre")
        .map(|r| r["value"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_mix_is_made_here_from_the_genres_the_asker_may_see_with_nothing_sent() {
    let s = setup(true).await;
    for description in ["Jazz", "rock from the 80s, nothing over 5 minutes"] {
        let (status, body) = mix(&s, &s.bob, description).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // Most tracks first, each genre once whatever its case, and only what bob may see.
        assert_eq!(
            body,
            expected(&s, description, &["Rock", "Art Rock", "Jazz"])
        );
        Rules::from_json(&body["rules"]).unwrap();
    }
    let (_, body) = mix(&s, &s.bob, "Jazz").await;
    assert_eq!(genres_of(&body)[0], "Jazz");
    let (_, body) = mix(&s, &s.bob, "rock from the 80s").await;
    assert!(
        body["rules"]["rules"]
            .as_array()
            .unwrap()
            .contains(&json!({ "field": "year", "op": "lessThan", "value": 1990 })),
        "{body}"
    );
    assert!(
        s.fake.seen.lock().unwrap().is_empty(),
        "OpenRouter was asked"
    );
}

#[tokio::test]
async fn a_genre_the_library_lacks_is_never_in_a_mix() {
    let s = setup(false).await;
    // The tiny tokenizer knows "space", so no other genre reads quite like it.
    let (status, body) = mix(&s, &s.bob, "space").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let named = genres_of(&body);
    assert!(
        named
            .iter()
            .all(|g| ["Rock", "Art Rock", "Jazz"].contains(&g.as_str())),
        "{body}"
    );
    let (_, body) = mix(&s, &s.alice, "space").await;
    assert_eq!(genres_of(&body)[0], "space");
    assert_eq!(
        body,
        expected(&s, "space", &["Rock", "Art Rock", "Jazz", "space"])
    );
}

#[tokio::test]
async fn openrouter_mixes_when_chosen_when_the_local_ai_is_off_or_without_the_head() {
    let s = setup(true).await;
    let from_openrouter = json!({ "names": [], "rejected": [],
        "rules": { "match": "all", "limit": 30,
                   "rules": [{ "field": "genre", "op": "is", "value": "Rock" }] } });
    let seen = || s.fake.seen.lock().unwrap().len();

    set(&s.pool, mix::MIX_SETTING, "openrouter").await;
    let (status, body) = mix(&s, &s.bob, "Jazz").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, from_openrouter);
    assert_eq!(seen(), 1);

    set(&s.pool, mix::MIX_SETTING, "local").await;
    let (_, body) = mix(&s, &s.bob, "Jazz").await;
    assert_eq!(genres_of(&body)[0], "Jazz");
    assert_eq!(seen(), 1);

    set(&s.pool, "MELETE_LOCAL_AI", "off").await;
    let (_, body) = mix(&s, &s.bob, "Jazz").await;
    assert_eq!(body, from_openrouter);
    assert_eq!(seen(), 2);

    set(&s.pool, "MELETE_LOCAL_AI", "on").await;
    std::fs::remove_file(s.dir.path().join(HEAD)).unwrap();
    let (_, body) = mix(&s, &s.bob, "Jazz").await;
    assert_eq!(body, from_openrouter);
    assert_eq!(seen(), 3);
}

#[tokio::test]
async fn local_mixes_turn_ai_on_and_arent_counted() {
    let s = setup(false).await;
    // Search handed to OpenRouter, which isn't set up: mixes alone are answered here.
    set(&s.pool, "MELETE_AI_SEARCH", "openrouter").await;
    let (_, about) = ask(&s.app, &s.alice, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["enabled"], true);
    for _ in 0..=SEARCHES_PER_HOUR {
        let (status, body) = mix(&s, &s.alice, "Jazz").await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, _) = mix(&s, &s.alice, "  ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    set(&s.pool, mix::MIX_SETTING, "openrouter").await;
    let (_, about) = ask(&s.app, &s.alice, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["enabled"], false);
    let (status, _) = mix(&s, &s.alice, "Jazz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

async fn music_search(s: &Setup, token: &str, query: &str) -> (StatusCode, Value) {
    let body = json!({ "query": query });
    ask(&s.app, token, "POST", "/api/v1/ai/music/search", body).await
}

/// The filters the encoder and head themselves, with the rules, make of `phrase` over
/// `genres` and `artists`.
fn expected_filters(s: &Setup, phrase: &str, genres: &[&str], artists: &[&str]) -> Value {
    let encoder = TextModel::load(s.dir.path(), &s.encoder, &tiny(), 1).unwrap();
    let mut texts = vec![phrase.to_owned()];
    texts.extend(genres.iter().map(|g| (*g).to_owned()));
    let vectors = encoder.embed_plain(&texts).unwrap();
    let device = Device::flex();
    let weights = std::fs::read(s.dir.path().join(HEAD)).unwrap();
    let head = MixRules::load(tiny().hidden_size, weights, &device).unwrap();
    let names: Vec<&[f32]> = vectors[1..].iter().map(Vec::as_slice).collect();
    let reading = head.read(&vectors[0], &names, &device).unwrap();
    let asked = mix::asked(&reading.wish, &texts[1..]);
    let artists: Vec<String> = artists.iter().map(|a| (*a).to_owned()).collect();
    let this_year = crate::aoide::discover::year_of(crate::db::unix_now().div_euclid(86_400));
    json!(crate::local_ai::music_search::filters(
        &asked,
        phrase,
        &texts[1..],
        &artists,
        this_year
    ))
}

#[tokio::test]
async fn music_by_a_sentence_is_read_here_with_nothing_sent_or_counted() {
    let s = setup(true).await;
    sqlx::raw_sql(
        "UPDATE music_tracks SET artist = 'Miles Davis' WHERE id = 2;
         UPDATE music_tracks SET album_artist = 'Secret Band' WHERE id = 4;",
    )
    .execute(&s.pool)
    .await
    .unwrap();
    let bobs = ["Rock", "Art Rock", "Jazz"];
    for phrase in [
        "upbeat rock from the nineties",
        "mes morceaux de jazz préférés des années 60, au hasard",
        "Miles Davis",
        "Secret Band",
    ] {
        let (status, body) = music_search(&s, &s.bob, phrase).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            expected_filters(&s, phrase, &bobs, &["Miles Davis"]),
            "{phrase}"
        );
    }
    // What the words say, whatever the untrained head reads.
    let (_, body) = music_search(&s, &s.bob, "upbeat rock from the nineties").await;
    assert_eq!(
        (&body["genres"], &body["from_year"], &body["to_year"]),
        (&json!(["Rock"]), &json!(1990), &json!(1999))
    );
    assert_eq!(body["search_term"], Value::Null);
    let french = "mes morceaux de jazz préférés des années 60, au hasard";
    let (_, body) = music_search(&s, &s.bob, french).await;
    assert_eq!(
        (&body["genres"], &body["from_year"], &body["liked_only"]),
        (&json!(["Jazz"]), &json!(1960), &json!(true))
    );
    assert_eq!(body["ordering"], "random");
    let (_, body) = music_search(&s, &s.bob, "Miles Davis").await;
    assert_eq!(body["search_term"], "Miles Davis");
    // An artist only in a library bob can't see is never his search term; alice's it is.
    let (_, body) = music_search(&s, &s.bob, "Secret Band").await;
    assert_eq!(body["search_term"], Value::Null);
    let (_, body) = music_search(&s, &s.alice, "Secret Band").await;
    assert_eq!(body["search_term"], "Secret Band");

    // Not counted against the hourly limit, and nothing went to OpenRouter.
    for _ in 0..=SEARCHES_PER_HOUR {
        let (status, _) = music_search(&s, &s.alice, "jazz").await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _) = music_search(&s, &s.alice, "  ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        s.fake.seen.lock().unwrap().is_empty(),
        "OpenRouter was asked"
    );
    let (_, about) = ask(&s.app, &s.alice, "GET", "/api/v1/ai", Value::Null).await;
    let music = &about["features"]["music_search"];
    assert_eq!(
        (&music["available"], &music["engine"]),
        (&json!(true), &json!("local"))
    );
}

#[tokio::test]
async fn music_by_a_sentence_goes_where_mixes_go() {
    let s = setup(true).await;
    set(&s.pool, mix::MIX_SETTING, "openrouter").await;
    let (status, body) = music_search(&s, &s.bob, "upbeat rock from the nineties").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(s.fake.seen.lock().unwrap().len(), 1);
    let (_, about) = ask(&s.app, &s.alice, "GET", "/api/v1/ai", Value::Null).await;
    assert_eq!(about["features"]["music_search"]["engine"], "openrouter");

    // With neither, it's off, and says so.
    let s = setup(false).await;
    std::fs::remove_file(s.dir.path().join(HEAD)).unwrap();
    let (status, _) = music_search(&s, &s.bob, "jazz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (_, about) = ask(&s.app, &s.alice, "GET", "/api/v1/ai", Value::Null).await;
    let music = &about["features"]["music_search"];
    assert_eq!(
        (&music["available"], &music["engine"]),
        (&json!(false), &Value::Null)
    );
}
