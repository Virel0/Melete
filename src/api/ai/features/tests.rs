use super::*;

/// Each feature's engine as the answer names it, by key.
fn named(facts: &Facts) -> Vec<(String, Value)> {
    let answer = answer(facts);
    let features = answer["features"].as_object().unwrap();
    features
        .iter()
        .map(|(key, f)| {
            assert_eq!(f["available"], !f["engine"].is_null(), "{key}");
            (key.clone(), f["engine"].clone())
        })
        .collect()
}

fn engine_of(facts: &Facts, key: &str) -> Value {
    named(facts)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, e)| e)
        .unwrap()
}

/// Every feature the local AI can answer, answered there.
fn everything_here() -> Facts {
    Facts {
        search: true,
        music_search: true,
        mixes: true,
        picks: LocalPicks::Answers,
        sound: true,
        translation: vec![("fr", vec!["en"])],
        speech: true,
        ..Facts::default()
    }
}

#[test]
fn with_neither_engine_nothing_is_on() {
    let answer = answer(&Facts::default());
    assert_eq!(answer["enabled"], false);
    assert_eq!(answer["sound_search"], false);
    let features = answer["features"].as_object().unwrap();
    let mut keys: Vec<&str> = features.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "mixes",
            "music_search",
            "picks",
            "search",
            "sound_search",
            "speech_subtitles",
            "subtitle_translation",
        ]
    );
    for (key, feature) in features {
        assert_eq!(feature["available"], false, "{key}");
        assert_eq!(feature["engine"], Value::Null, "{key}");
    }
    assert_eq!(features["subtitle_translation"]["pairs"], json!([]));
}

#[test]
fn openrouter_answers_what_it_can_and_picks_only_while_ai_picks_are_on() {
    let facts = Facts {
        openrouter: true,
        ..Facts::default()
    };
    let answer = answer(&facts);
    assert_eq!(answer["enabled"], true);
    for key in ["search", "music_search", "mixes"] {
        assert_eq!(engine_of(&facts, key), "openrouter", "{key}");
    }
    for key in [
        "picks",
        "sound_search",
        "subtitle_translation",
        "speech_subtitles",
    ] {
        assert_eq!(engine_of(&facts, key), Value::Null, "{key}");
    }
    let picks = Facts {
        ai_picks: true,
        ..facts
    };
    assert_eq!(engine_of(&picks, "picks"), "openrouter");
}

#[test]
fn the_local_ai_answers_first_wherever_it_can() {
    for openrouter in [false, true] {
        let facts = Facts {
            openrouter,
            ai_picks: openrouter,
            ..everything_here()
        };
        for (key, engine) in named(&facts) {
            assert_eq!(engine, "local", "{key}");
        }
        let answer = answer(&facts);
        assert_eq!(answer["enabled"], true);
        assert_eq!(answer["sound_search"], true);
    }
}

#[test]
fn a_feature_the_local_ai_cant_answer_goes_to_openrouter_when_it_can() {
    let facts = Facts {
        openrouter: true,
        ai_picks: true,
        search: false,
        mixes: false,
        ..everything_here()
    };
    assert_eq!(engine_of(&facts, "search"), "openrouter");
    assert_eq!(engine_of(&facts, "mixes"), "openrouter");
    assert_eq!(engine_of(&facts, "music_search"), "local");
}

/// Picks asked of the local AI with nothing to pick from don't go to OpenRouter, so they're
/// said to be off rather than on.
#[test]
fn picks_the_local_ai_cant_make_are_off() {
    let facts = Facts {
        openrouter: true,
        ai_picks: true,
        picks: LocalPicks::Stuck,
        ..Facts::default()
    };
    assert_eq!(engine_of(&facts, "picks"), Value::Null);
}

/// `enabled` is what it always was: finding by description or mixes can be asked for. Search by
/// sound, picks, translation and subtitles from speech don't turn it on.
#[test]
fn enabled_keeps_its_meaning() {
    for (facts, enabled) in [
        (
            Facts {
                search: true,
                ..Facts::default()
            },
            true,
        ),
        (
            Facts {
                mixes: true,
                ..Facts::default()
            },
            true,
        ),
        (
            Facts {
                music_search: true,
                ..Facts::default()
            },
            true,
        ),
        (
            Facts {
                search: false,
                music_search: false,
                mixes: false,
                ..everything_here()
            },
            false,
        ),
    ] {
        assert_eq!(answer(&facts)["enabled"], enabled, "{facts:?}");
    }
}

#[test]
fn translation_lists_its_pairs() {
    let facts = Facts {
        translation: vec![("en", vec!["fr"]), ("fr", vec!["en"])],
        ..Facts::default()
    };
    let answer = answer(&facts);
    let translation = &answer["features"]["subtitle_translation"];
    assert_eq!(
        (&translation["available"], &translation["engine"]),
        (&json!(true), &json!("local"))
    );
    assert_eq!(
        translation["pairs"],
        json!([{ "from": "en", "to": ["fr"] }, { "from": "fr", "to": ["en"] }])
    );
    assert_eq!(answer["enabled"], false);
}

#[test]
fn the_pairs_are_the_catalogues_by_language_read() {
    let all: Vec<&Model> = TRANSLATORS.iter().collect();
    assert_eq!(
        pairs(&all),
        [
            ("de", vec!["en", "fr"]),
            ("en", vec!["fr"]),
            ("es", vec!["en", "fr"]),
            ("fr", vec!["en"]),
            ("it", vec!["en", "fr"]),
            ("ja", vec!["en", "fr"]),
        ]
    );
    assert_eq!(pairs(&[&TRANSLATORS[0]]), [("fr", vec!["en"])]);
    assert!(pairs(&[&VOICE_ACTIVITY]).is_empty());
}

/// Settings alone, with no models' files: nothing answers here, whatever is turned on.
#[tokio::test]
async fn without_the_models_files_the_local_ai_answers_nothing() {
    let pool = crate::db::open_in_memory().await;
    for (name, value) in [
        ("MELETE_LOCAL_AI", "on"),
        ("MELETE_AI_PICKS", "on"),
        ("MELETE_LOCAL_AI_SOUND_SEARCH", "on"),
        ("MELETE_LOCAL_AI_TRANSLATION", "on"),
        ("MELETE_LOCAL_AI_SUBTITLES", "small"),
    ] {
        sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
            .bind(name)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }
    let app = routes(pool.clone(), None);
    let user = crate::auth::testing::user(&pool, "alice", false).await;
    let (_, token) = crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
        .await
        .unwrap();
    let request = axum::http::Request::get("/api/v1/ai")
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = tower::ServiceExt::oneshot(app, request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["enabled"], false);
    for (key, feature) in answer["features"].as_object().unwrap() {
        assert_eq!(feature["available"], false, "{key}");
    }
}
