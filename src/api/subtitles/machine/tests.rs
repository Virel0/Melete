use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::db;
use crate::library::{LibraryConfig, LibraryKind, sync_config};
use crate::local_ai::subtitles::making;

/// The speech-made subtitle these tests keep.
const SPOKEN: &str = "WEBVTT\n\nNOTE Made by speech to text (speech-to-text-1) on this server\n\n\
                      00:00:00.500 --> 00:00:01.500\nHello {there} &amp; welcome\n\n\
                      00:00:01.500 --> 00:00:01.990\n<i>Quietly</i>\n\n";

struct Fixture {
    pool: SqlitePool,
    app: Router,
    user_id: i64,
    token: String,
    token_id: i64,
    size: i64,
    dir: tempfile::TempDir,
}

/// File 1: the test clip (320×240), in library 1, seen by a user who isn't an admin.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let clip = crate::probe::testing::make_clip(dir.path());
    std::fs::rename(&clip, library.join("clip.mkv")).unwrap();
    let size = std::fs::metadata(library.join("clip.mkv")).unwrap().len() as i64;
    let pool = db::open_in_memory().await;
    let config = LibraryConfig {
        name: "movies".into(),
        kind: LibraryKind::Movies,
        path: library,
    };
    sync_config(&pool, &[config]).await.unwrap();
    sqlx::query(
        "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
         VALUES (1, 1, 'clip.mkv', 'Clip', 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation) VALUES (1, 1, 'clip.mkv', ?, 1, 1, 1, 1)",
    )
    .bind(size)
    .execute(&pool)
    .await
    .unwrap();
    let user = crate::auth::testing::user(&pool, "u", false).await;
    let (token_id, token) = auth::issue_token(&pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap();
    let app = super::super::routes(
        pool.clone(),
        "ffprobe".into(),
        "ffmpeg".into(),
        dir.path().join("cache"),
    );
    Fixture {
        pool,
        app,
        user_id: user.id,
        token,
        token_id,
        size,
        dir,
    }
}

/// Keeps `vtt` as the subtitle made from the clip's speech, in `language`.
async fn made_from_speech(f: &Fixture, language: &str, vtt: &str) -> String {
    let kept = making::path(&f.dir.path().join("cache"), 1, f.size, 1);
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, vtt).unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO machine_subtitles (file_id, size, modified_at, outcome, model,
             language, cues, error, made_at) VALUES (1, ?, 1, 'made', 'speech-to-text-1', ?, 2, NULL, 0)",
    )
    .bind(f.size)
    .bind(language)
    .execute(&f.pool)
    .await
    .unwrap();
    track_id(&format!("speech:{language}"))
}

/// Keeps `vtt` as the clip's subtitle translated into `language`.
async fn translated(f: &Fixture, language: &str, vtt: &str) -> String {
    let cache = f.dir.path().join("cache");
    let kept = translating::path(&cache, (1, f.size, 1), language);
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, vtt).unwrap();
    sqlx::query(
        "INSERT INTO machine_translations (file_id, size, modified_at, language, source_track,
             source_language, model, state, cues, error, asked_at, made_at)
         VALUES (1, ?, 1, ?, 's2', 'en', 'translation-en-fr-1', 'made', 1, NULL, 0, 1)",
    )
    .bind(f.size)
    .bind(language)
    .execute(&f.pool)
    .await
    .unwrap();
    track_id(&format!("translated:{language}"))
}

async fn stream_token(f: &Fixture) -> String {
    let Ok((token, _)) =
        super::super::super::playback::create_play_session(&f.pool, f.token_id, 1, None).await
    else {
        panic!("creating a stream link failed");
    };
    token
}

/// A GET without headers, as a player loads what's under a stream link: its status, its
/// Content-Type and its body.
async fn get(f: &Fixture, uri: &str) -> (StatusCode, Option<String>, Vec<u8>) {
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, content_type, body.to_vec())
}

/// The machine-made track `track` as the file's subtitle list gives it.
async fn listed(f: &Fixture, track: &str) -> Value {
    let request = Request::get("/api/v1/files/1/subtitles")
        .header(header::AUTHORIZATION, format!("Bearer {}", f.token))
        .body(Body::empty())
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let tracks: Vec<Value> = serde_json::from_slice(&body).unwrap();
    tracks
        .into_iter()
        .find(|t| t["track"] == track)
        .unwrap_or_else(|| panic!("{track} isn't listed"))
}

#[tokio::test]
async fn machine_made_subtitles_are_also_served_styled_as_ass_for_the_videos_size() {
    let f = fixture().await;
    let track = made_from_speech(&f, "en", SPOKEN).await;
    let token = stream_token(&f).await;
    let entry = listed(&f, &track).await;
    assert_eq!(
        (&entry["ass"], &entry["machine_made"]),
        (&json!(true), &json!(true))
    );
    let ass_url = entry["ass_url"].as_str().unwrap();
    assert_eq!(ass_url, format!("subtitles/{track}.ass"));

    let (status, content_type, body) = get(&f, &format!("/api/v1/stream/{token}/{ass_url}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type.as_deref(), Some("text/x-ass; charset=UTF-8"));
    let script = String::from_utf8(body).unwrap();
    assert!(script.starts_with("[Script Info]\n"), "{script}");
    for row in [
        "Title: Machine-made",
        "PlayResX: 320",
        "PlayResY: 240",
        "Style: Default,Source Sans 3 Semibold,16,",
        "Dialogue: 0,0:00:00.50,0:00:01.50,Default,,0,0,0,,Hello \\{there\\} & welcome",
        "Dialogue: 0,0:00:01.50,0:00:01.99,Default,,0,0,0,,{\\i1}Quietly",
    ] {
        assert!(
            script.lines().any(|l| l.starts_with(row)),
            "{row} in {script}"
        );
    }

    // The WebVTT is still served, as kept.
    let (status, content_type, body) =
        get(&f, &format!("/api/v1/stream/{token}/subtitles/{track}.vtt")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type.as_deref(), Some("text/vtt; charset=utf-8"));
    assert_eq!(String::from_utf8(body).unwrap(), SPOKEN);

    // A translated one is styled the same way.
    let french = translated(
        &f,
        "fr",
        "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nBonjour\n\n",
    )
    .await;
    let (status, _, body) = get(
        &f,
        &format!("/api/v1/stream/{token}/subtitles/{french}.ass"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let script = String::from_utf8(body).unwrap();
    assert!(script.contains("\nTitle: Machine-translated\n"), "{script}");
    assert!(
        script.contains("\nStyle: Default,Source Sans 3 Semibold,"),
        "{script}"
    );
    assert!(
        script.contains("\nDialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,Bonjour\n"),
        "{script}"
    );

    for other in ["m00000000.ass", "m.ass", "mzz.ass"] {
        let uri = format!("/api/v1/stream/{token}/subtitles/{other}");
        assert_eq!(get(&f, &uri).await.0, StatusCode::NOT_FOUND, "{other}");
    }
}

#[tokio::test]
async fn text_the_font_lacks_letters_for_stays_webvtt_only() {
    let f = fixture().await;
    let vtt = "WEBVTT\n\n00:00:00.500 --> 00:00:01.500\nこんにちは\n\n";
    let track = made_from_speech(&f, "ja", vtt).await;
    let token = stream_token(&f).await;
    // Listed without a styled version, so no app is given a URL that fails.
    let entry = listed(&f, &track).await;
    assert_eq!(
        (&entry["ass"], &entry["ass_url"], &entry["machine_made"]),
        (&json!(false), &Value::Null, &json!(true))
    );
    let (status, _, body) = get(&f, &format!("/api/v1/stream/{token}/subtitles/{track}.ass")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        String::from_utf8(body)
            .unwrap()
            .contains("use their WebVTT")
    );
    let (status, _, body) = get(&f, &format!("/api/v1/stream/{token}/subtitles/{track}.vtt")).await;
    assert_eq!(
        (status, String::from_utf8(body).unwrap().as_str()),
        (StatusCode::OK, vtt)
    );
}

#[tokio::test]
async fn the_font_is_listed_and_served_only_for_a_file_with_machine_made_subtitles() {
    let f = fixture().await;
    let token = stream_token(&f).await;
    let fonts = format!("/api/v1/stream/{token}/fonts");
    let the_font = format!("/api/v1/stream/{token}/fonts/80000");
    let (status, _, body) = get(&f, &fonts).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!([]));
    assert_eq!(get(&f, &the_font).await.0, StatusCode::NOT_FOUND);

    made_from_speech(&f, "en", SPOKEN).await;
    let (status, _, body) = get(&f, &fonts).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!([{ "id": 80000, "file_name": "SourceSans3-Semibold.ttf", "mime_type": "font/ttf",
                 "size": font::FONT.len(), "url": the_font }])
    );
    let (status, content_type, body) = get(&f, &the_font).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type.as_deref(), Some("font/ttf"));
    assert_eq!(body, font::FONT);

    // Made for another version of the file: neither the font nor the subtitles.
    sqlx::query("UPDATE machine_subtitles SET size = size + 1")
        .execute(&f.pool)
        .await
        .unwrap();
    let (_, _, body) = get(&f, &fonts).await;
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!([]));
    assert_eq!(get(&f, &the_font).await.0, StatusCode::NOT_FOUND);
    let track = track_id("speech:en");
    let uri = format!("/api/v1/stream/{token}/subtitles/{track}.ass");
    assert_eq!(get(&f, &uri).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_a_link_whose_holder_may_still_see_the_file_gets_them() {
    let f = fixture().await;
    let track = made_from_speech(&f, "en", SPOKEN).await;
    let token = stream_token(&f).await;
    let uris = [
        format!("/api/v1/stream/{token}/subtitles/{track}.ass"),
        format!("/api/v1/stream/{token}/fonts/80000"),
    ];
    for uri in &uris {
        assert_eq!(get(&f, uri).await.0, StatusCode::OK, "{uri}");
    }

    // The user is limited to no library at all: the link stops working.
    let elsewhere = crate::access::Restriction {
        libraries: Some(Vec::new()),
        max_age: None,
    };
    crate::access::set_restriction(&f.pool, f.user_id, Some(&elsewhere))
        .await
        .unwrap();
    for uri in &uris {
        assert_eq!(get(&f, uri).await.0, StatusCode::NOT_FOUND, "{uri}");
    }
    let (status, _, body) = get(&f, &format!("/api/v1/stream/{token}/fonts")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    crate::access::set_restriction(&f.pool, f.user_id, None)
        .await
        .unwrap();
    for uri in &uris {
        assert_eq!(get(&f, uri).await.0, StatusCode::OK, "{uri}");
    }

    // Not a stream link, an unknown one, or one whose sign-in has ended.
    let bad = format!("/api/v1/stream/mlt_x/subtitles/{track}.ass");
    assert_eq!(get(&f, &bad).await.0, StatusCode::BAD_REQUEST);
    let unknown = format!("/api/v1/stream/mls_unknown/subtitles/{track}.ass");
    assert_eq!(get(&f, &unknown).await.0, StatusCode::NOT_FOUND);
    sqlx::query("DELETE FROM tokens WHERE id = ?")
        .bind(f.token_id)
        .execute(&f.pool)
        .await
        .unwrap();
    for uri in &uris {
        assert_eq!(get(&f, uri).await.0, StatusCode::NOT_FOUND, "{uri}");
    }
}
