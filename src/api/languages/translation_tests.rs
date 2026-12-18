//! Playing picks a subtitle the local AI already translated, only while it's kept and nothing
//! a person made is in the viewer's language.

use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};
use crate::db;
use crate::library::{LibraryConfig, LibraryKind, sync_config};
use crate::local_ai::subtitles::track_id;
use crate::local_ai::translating;

/// A movie in Japanese with Japanese and English subtitles inside it.
const MOVIE: &str = r#"{"container": "matroska,webm", "duration_seconds": 5400.0, "bit_rate": null,
    "video": [],
    "audio": [
        {"index": 1, "codec": "aac", "profile": null, "channels": 2, "channel_layout": null,
         "language": "jpn", "title": null, "default": true}],
    "subtitles": [
        {"index": 2, "codec": "subrip", "language": "jpn", "title": null, "default": true,
         "forced": false, "text": true},
        {"index": 3, "codec": "subrip", "language": "eng", "title": null, "default": false,
         "forced": false, "text": true}]}"#;

struct Fixture {
    pool: SqlitePool,
    app: Router,
    folder: std::path::PathBuf,
    subtitles: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let movies = dir.path().join("movies");
    let folder = movies.join("Movie");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("movie.mkv"), b"x").unwrap();
    let pool = db::open_in_memory().await;
    let libraries = [LibraryConfig {
        name: "movies".into(),
        kind: LibraryKind::Movies,
        path: movies,
    }];
    sync_config(&pool, &libraries).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Movie', 'Movie', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id, season,
             episode, movie_id, first_seen_generation, seen_generation)
             VALUES (1, 1, 'Movie/movie.mkv', 1, 1, NULL, NULL, NULL, 1, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_probes (file_id, size, modified_at, probed_at, info)
         VALUES (1, 1, 1, 1, ?)",
    )
    .bind(MOVIE)
    .execute(&pool)
    .await
    .unwrap();
    let subtitles = dir.path().join("subtitles");
    let app =
        super::super::playback::routes_with(pool.clone(), "ffprobe".into(), subtitles.clone());
    Fixture {
        pool,
        app,
        folder,
        subtitles,
        _dir: dir,
    }
}

/// A viewer who reads Spanish subtitles, and only those, whenever the audio isn't Spanish.
async fn viewer(f: &Fixture) -> String {
    let user = crate::auth::testing::user(&f.pool, "viewer", false).await;
    let token = auth::issue_token(&f.pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1;
    let preferences = track_picks::Preferences {
        audio: vec![Language::parse("ja").unwrap()],
        subtitles: vec![Language::parse("es").unwrap()],
        mode: track_picks::SubtitleMode::Foreign,
    };
    track_picks::set_preferences(&f.pool, user.id, &preferences)
        .await
        .unwrap();
    token
}

/// A translation into Spanish in `state`, with its file kept or not.
async fn translation(f: &Fixture, state: &str, kept: bool) {
    let (cues, made_at) = if state == "made" {
        (12, Some(2))
    } else {
        (0, None)
    };
    sqlx::query(
        "INSERT INTO machine_translations (file_id, size, modified_at, language, source_track,
             source_language, model, state, cues, error, asked_at, made_at)
         VALUES (1, 1, 1, 'es', 's3', 'en', 'translation-en-es-1', ?, ?, NULL, 1, ?)",
    )
    .bind(state)
    .bind(cues)
    .bind(made_at)
    .execute(&f.pool)
    .await
    .unwrap();
    if kept {
        let path = translating::path(&f.subtitles, (1, 1, 1), "es");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHola\n").unwrap();
    }
}

async fn subtitle(f: &Fixture, token: &str) -> (Value, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/files/1/play")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let tracks = &body["tracks"];
    (
        tracks["subtitle"].clone(),
        tracks["subtitle_reason"].clone(),
    )
}

#[tokio::test]
async fn a_kept_translation_into_the_viewers_language_is_picked_and_says_so() {
    let f = fixture().await;
    let token = viewer(&f).await;
    // Japanese and English only: nothing in Spanish yet.
    assert_eq!(subtitle(&f, &token).await, (Value::Null, json!("no_match")));
    translation(&f, "made", true).await;
    assert_eq!(
        subtitle(&f, &token).await,
        (
            json!(track_id("translated:es")),
            json!("machine_translation")
        )
    );
}

#[tokio::test]
async fn only_a_translation_made_and_still_kept_counts() {
    let f = fixture().await;
    let token = viewer(&f).await;
    // Still being made: never picked, and playing doesn't ask for one either.
    translation(&f, "waiting", false).await;
    assert_eq!(subtitle(&f, &token).await, (Value::Null, json!("no_match")));
    let asked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM machine_translations")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(asked, 1);
    // Made, but its file is gone: not offered.
    sqlx::query("DELETE FROM machine_translations")
        .execute(&f.pool)
        .await
        .unwrap();
    translation(&f, "made", false).await;
    assert_eq!(subtitle(&f, &token).await, (Value::Null, json!("no_match")));
}

#[tokio::test]
async fn a_spanish_subtitle_beside_the_file_wins_over_the_translation() {
    let f = fixture().await;
    let token = viewer(&f).await;
    translation(&f, "made", true).await;
    std::fs::write(
        f.folder.join("movie.es.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHola\n",
    )
    .unwrap();
    let (track, reason) = subtitle(&f, &token).await;
    assert!(
        track.as_str().is_some_and(|t| t.starts_with('x')),
        "{track}"
    );
    assert_eq!(reason, json!("foreign_audio"));
}

#[tokio::test]
async fn a_spanish_subtitle_fetched_for_the_file_keeps_the_translation_out() {
    let f = fixture().await;
    let token = viewer(&f).await;
    translation(&f, "made", true).await;
    sqlx::query(
        "INSERT INTO opensubtitles_fetched (file_id, size, modified_at, language,
             subtitle_file_id, hearing_impaired, fetched_at) VALUES (1, 1, 1, 'es', 1, 0, 0)",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    // Picking doesn't see fetched subtitles; it leaves the choice to the viewer rather than
    // put a machine's Spanish before a person's.
    assert_eq!(subtitle(&f, &token).await, (Value::Null, json!("no_match")));
}
