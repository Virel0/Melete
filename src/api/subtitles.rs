//! Subtitle tracks for the apps: a file's list of embedded and external tracks, those fetched
//! for it (styled ones an admin asked for included) and those the local AI made for it, and text tracks as WebVTT behind the stream
//! link's token, so players can load them without headers; ASS/SSA tracks also as they are,
//! with the fonts the video carries, and machine-made ones also styled as ASS.

mod machine;
mod originals;
mod styled;
pub(super) mod translate;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router, middleware};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_playback, require_user};
use super::playback::{
    LINKS, LoadedFile, STREAM_PREFIX, link_sees, load_file, require_playable, resolve,
};
use crate::auth;
use crate::db::unix_now;
use crate::subtitles::{self, Sidecar, Source};

#[derive(Clone)]
struct SubtitleState {
    pool: SqlitePool,
    ffprobe: Arc<PathBuf>,
    ffmpeg: Arc<PathBuf>,
    cache: Arc<PathBuf>,
}

/// A file's subtitle list, for everyone signed in, asking for one translated, for those who
/// may play it, and text tracks behind the stream link's own token.
pub fn routes(pool: SqlitePool, ffprobe: PathBuf, ffmpeg: PathBuf, cache: PathBuf) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    let signed_in = Router::new()
        .route("/api/v1/files/{id}/subtitles", get(list))
        .route_layer(middleware::from_fn_with_state(auth.clone(), require_user));
    // Part of playing, so playback keys reach it too.
    let playing = Router::new()
        .route(
            "/api/v1/files/{id}/subtitles/translate",
            post(translate::translate),
        )
        .route(
            "/api/v1/files/{id}/subtitles/translations",
            get(translate::translations),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_playback));
    // The stream link's own token is the credential here.
    let tracks = Router::new()
        .route("/api/v1/stream/{token}/subtitles/{track}", get(track))
        .route("/api/v1/stream/{token}/fonts", get(originals::fonts))
        .route("/api/v1/stream/{token}/fonts/{font}", get(originals::font));
    // A watch party guest's pass is the credential here.
    let guest = Router::new()
        .route("/api/v1/party/subtitles", get(guest_list))
        .route_layer(middleware::from_fn_with_state(
            pool.clone(),
            super::party_guests::require_guest,
        ));
    signed_in
        .merge(playing)
        .merge(tracks)
        .merge(guest)
        .with_state(SubtitleState {
            pool,
            ffprobe: Arc::new(ffprobe),
            ffmpeg: Arc::new(ffmpeg),
            cache: Arc::new(cache),
        })
}

pub(super) use crate::subtitles::{embedded_key, sidecar_key};

pub(super) async fn sidecars_of(video: PathBuf) -> Result<Vec<Sidecar>, ApiError> {
    tokio::task::spawn_blocking(move || subtitles::sidecars(&video))
        .await?
        .map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "the file's folder can't be read right now",
            )
        })
}

/// Every subtitle track of a file: embedded (`s{index}`), files beside it (`x{n}`), fetched
/// (`o…`), machine-made (`m…`) and styled ones fetched when an admin asked (`f…`).
async fn list(
    State(state): State<SubtitleState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_playable(&state.pool, &current.access, id).await?;
    Ok(Json(tracks_of(&state, id).await?))
}

/// The same for a watch party guest: the tracks of the file their party plays.
async fn guest_list(
    State(state): State<SubtitleState>,
    Extension(guest): Extension<crate::watch_party::guests::Guest>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let id = super::party_guests::playing(&state.pool, &guest).await?;
    Ok(Json(tracks_of(&state, id).await?))
}

/// Every subtitle track of file `id`.
async fn tracks_of(state: &SubtitleState, id: i64) -> Result<Vec<Value>, ApiError> {
    let file = load_file(&state.pool, &state.ffprobe, id).await?;
    let video = resolve(&file.root, &file.rel_path).await?;
    let mut tracks: Vec<Value> = file
        .media
        .iter()
        .flat_map(|m| &m.subtitles)
        .map(|s| {
            let track = format!("s{}", s.index);
            json!({
                "ass": subtitles::is_ass(&s.codec),
                "ass_url": ass_url(&track, &s.codec),
                "track": track,
                "source": "embedded",
                "codec": s.codec,
                "language": s.language,
                "title": s.title,
                "default": s.default,
                "forced": s.counts_as_forced(),
                "hearing_impaired": false,
                "text": s.text,
                "file": null,
                "encoding": null,
            })
        })
        .collect();
    let fetched = crate::opensubtitles::fetched_for(&state.pool, id).await?;
    let sidecars = sidecars_of(video).await?;
    // Guessed from each file as converting it does, so a wrong guess can be seen.
    let paths: Vec<PathBuf> = sidecars.iter().map(|s| s.path.clone()).collect();
    let encodings: Vec<Option<&str>> = tokio::task::spawn_blocking(move || {
        paths.iter().map(|p| subtitles::file_encoding(p)).collect()
    })
    .await?;
    for (s, encoding) in sidecars.into_iter().zip(encodings) {
        let track = format!("x{}", s.id);
        tracks.push(json!({
            "ass": subtitles::is_ass(&s.codec),
            "ass_url": ass_url(&track, &s.codec),
            "track": track,
            "source": "external",
            "codec": s.codec,
            "language": s.language,
            "title": null,
            "default": false,
            "forced": s.forced,
            "hearing_impaired": s.hearing_impaired,
            "text": true,
            "file": s.file,
            "encoding": encoding,
        }));
    }
    let version = (file.id, file.size, file.modified_at);
    let fetched_paths: Vec<PathBuf> = fetched
        .iter()
        .map(|f| crate::opensubtitles::fetched_path(&state.cache, version, &f.language))
        .collect();
    let fetched_encodings: Vec<Option<&str>> = tokio::task::spawn_blocking(move || {
        fetched_paths
            .iter()
            .map(|p| subtitles::file_encoding(p))
            .collect()
    })
    .await?;
    for (f, encoding) in fetched.iter().zip(fetched_encodings) {
        tracks.push(super::subtitle_search::fetched_track(f, encoding));
    }
    for made in machine::made_for(state, &file).await? {
        tracks.push(machine::listed(&made).await?);
    }
    if let Some((kept, _)) = styled::kept_for(state, &file).await? {
        tracks.push(styled::listed(&kept));
    }
    Ok(tracks)
}

/// Where an ASS/SSA track is as it is, relative to the stream URL as the WebVTT one is; None
/// for other tracks.
fn ass_url(track: &str, codec: &str) -> Option<String> {
    subtitles::is_ass(codec).then(|| format!("subtitles/{track}.ass"))
}

/// The file a stream link opens, while the link is current and its holder may see the file.
async fn linked_file(pool: &SqlitePool, token: &str) -> Result<i64, ApiError> {
    if !token.starts_with(STREAM_PREFIX) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "not a stream link"));
    }
    let session: Option<(i64, i64, Option<i64>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT file_id, token_id, guest_id FROM {LINKS} WHERE token_hash = ? AND expires_at > ?"
    )))
    .bind(auth::token_hash(token))
    .bind(unix_now())
    .fetch_optional(pool)
    .await?;
    if let Some((id, token_id, guest_id)) = session
        && link_sees(pool, (token_id, guest_id), id).await?
    {
        return Ok(id);
    }
    Err(ApiError::new(
        StatusCode::NOT_FOUND,
        "this stream link is unknown or has expired; ask to play again",
    ))
}

/// The answer to a conversion that failed: busy, or a failure logged with the file's path.
fn conversion_failed(rel_path: &str, err: anyhow::Error) -> ApiError {
    if err.is::<subtitles::Busy>() {
        return ApiError::new(StatusCode::SERVICE_UNAVAILABLE, err.to_string());
    }
    tracing::warn!(
        rel_path,
        error = format!("{err:#}"),
        "subtitle conversion failed"
    );
    ApiError::new(StatusCode::BAD_GATEWAY, "converting the subtitles failed")
}

/// One text track as WebVTT, an ASS/SSA track as it is, or a machine-made one styled as ASS,
/// for a stream link's file.
async fn track(
    State(state): State<SubtitleState>,
    Path((token, track)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let file_id = linked_file(&state.pool, &token).await?;
    if let Some(name) = track.strip_suffix(".ass") {
        if name.starts_with('m') {
            return machine::ass(&state, file_id, name).await;
        }
        return originals::ass(&state, file_id, name).await;
    }
    let no_track = || ApiError::new(StatusCode::NOT_FOUND, "no such subtitle track");
    let name = track.strip_suffix(".vtt").ok_or_else(no_track)?;
    let file = load_file(&state.pool, &state.ffprobe, file_id).await?;
    let vtt = webvtt_of(&state, &file, name).await?;
    Ok(([(header::CONTENT_TYPE, "text/vtt; charset=utf-8")], vtt).into_response())
}

/// Text track `name` (its id in the subtitle list) of `file`, as WebVTT.
async fn webvtt_of(
    state: &SubtitleState,
    file: &LoadedFile,
    name: &str,
) -> Result<Vec<u8>, ApiError> {
    let no_track = || ApiError::new(StatusCode::NOT_FOUND, "no such subtitle track");
    let video = resolve(&file.root, &file.rel_path).await?;
    let vtt = if let Some(index) = name.strip_prefix('s').and_then(|i| i.parse::<i64>().ok()) {
        let stream = file
            .media
            .iter()
            .flat_map(|m| &m.subtitles)
            .find(|s| s.index == index)
            .ok_or_else(no_track)?;
        if !stream.text {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "picture subtitles can't be turned into text; burn them in when transcoding",
            ));
        }
        // Keyed to the file's version, so a replaced file is converted afresh.
        let key = embedded_key(file.id, index, file.size, file.modified_at);
        let source = Source::Embedded {
            video: &video,
            index,
        };
        #[cfg(feature = "pieria")]
        let program = std::env::var_os("MELETE_PIERIA_SUBTITLES").map(std::path::PathBuf::from);
        #[cfg(feature = "pieria")]
        let (source, key) = match (program.as_deref(), &file.media) {
            // A track ffmpeg already converted is served as it is.
            (Some(program), Some(media))
                if crate::probe::pieria::source::library_text::supported(program, stream)
                    && !tokio::fs::try_exists(state.cache.join(format!("{key}.vtt")))
                        .await
                        .unwrap_or(false) =>
            {
                (
                    Source::LibraryText {
                        video: &video,
                        media,
                        track: stream,
                        program,
                    },
                    crate::probe::pieria::source::library_text::key(&key),
                )
            }
            _ => (source, key),
        };
        subtitles::webvtt(&state.ffmpeg, &state.cache, &key, source).await
    } else if name.starts_with('o') {
        let fetched = crate::opensubtitles::fetched_for(&state.pool, file.id).await?;
        let fetched = fetched
            .iter()
            .find(|f| crate::opensubtitles::track_id(&f.language) == name)
            .ok_or_else(no_track)?;
        let version = (file.id, file.size, file.modified_at);
        let path = crate::opensubtitles::fetched_path(&state.cache, version, &fetched.language);
        // Keyed to the video's version, as embedded tracks are.
        let key = format!("{}-{name}-{}-{}", file.id, file.size, file.modified_at);
        subtitles::webvtt(&state.ffmpeg, &state.cache, &key, Source::Sidecar(&path)).await
    } else if name.starts_with('f') {
        let path = styled::script(state, file, name)
            .await?
            .ok_or_else(no_track)?;
        // Keyed to the video's version, as the script kept for it is.
        let key = format!("{}-{name}-{}-{}", file.id, file.size, file.modified_at);
        subtitles::webvtt(&state.ffmpeg, &state.cache, &key, Source::Sidecar(&path)).await
    } else if name.starts_with('m') {
        let vtt = machine::vtt(state, file, name)
            .await?
            .ok_or_else(no_track)?;
        anyhow::Ok(vtt)
    } else if let Some(id) = name.strip_prefix('x') {
        let sidecars = sidecars_of(video).await?;
        let sidecar = sidecars.iter().find(|s| s.id == id).ok_or_else(no_track)?;
        let key = sidecar_key(file.id, sidecar);
        subtitles::webvtt(
            &state.ffmpeg,
            &state.cache,
            &key,
            Source::Sidecar(&sidecar.path),
        )
        .await
    } else {
        return Err(no_track());
    };
    vtt.map_err(|err| conversion_failed(&file.rel_path, err))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::TokenKind;
    use crate::db;
    use crate::library::{LibraryConfig, LibraryKind, sync_config};

    struct Fixture {
        pool: SqlitePool,
        app: Router,
        token: String,
        token_id: i64,
        _dir: tempfile::TempDir,
    }

    /// File 1: the test clip (embedded forced French SRT at stream 2) with `clip.en.srt` beside it.
    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir(&library).unwrap();
        let clip = crate::probe::testing::make_clip(dir.path());
        std::fs::rename(&clip, library.join("clip.mkv")).unwrap();
        std::fs::write(
            library.join("clip.en.srt"),
            "1\n00:00:00,500 --> 00:00:01,500\nHi there\n",
        )
        .unwrap();
        let size = std::fs::metadata(library.join("clip.mkv")).unwrap().len() as i64;

        let pool = db::open_in_memory().await;
        let config = LibraryConfig {
            name: "movies".into(),
            kind: LibraryKind::Movies,
            path: library,
        };
        sync_config(&pool, &[config]).await.unwrap();
        sqlx::query("INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation) VALUES (1, 1, 'clip.mkv', 'Clip', 1)")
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
        let app = routes(
            pool.clone(),
            "ffprobe".into(),
            "ffmpeg".into(),
            dir.path().join("cache"),
        );
        Fixture {
            pool,
            app,
            token,
            token_id,
            _dir: dir,
        }
    }

    async fn get(f: &Fixture, uri: &str, signed_in: bool) -> (StatusCode, Option<String>, Vec<u8>) {
        let mut request = Request::get(uri);
        if signed_in {
            request = request.header(header::AUTHORIZATION, format!("Bearer {}", f.token));
        }
        let response = f
            .app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_owned());
        (
            status,
            content_type,
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
    }

    async fn stream_token(f: &Fixture) -> String {
        let Ok((token, _)) =
            super::super::playback::create_play_session(&f.pool, f.token_id, 1, None).await
        else {
            panic!("creating a stream link failed");
        };
        token
    }

    #[tokio::test]
    async fn lists_embedded_and_external_tracks() {
        let f = fixture().await;
        let (status, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(status, StatusCode::OK);
        let tracks: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            tracks,
            json!([
                { "track": "s2", "source": "embedded", "codec": "subrip", "language": "fre", "title": null,
                  "default": false, "forced": true, "hearing_impaired": false, "text": true, "file": null,
                  "encoding": null, "ass": false, "ass_url": null },
                { "track": "xed0587fb", "source": "external", "codec": "subrip", "language": "en", "title": null,
                  "default": false, "forced": false, "hearing_impaired": false, "text": true, "file": "clip.en.srt",
                  "encoding": "UTF-8", "ass": false, "ass_url": null },
            ])
        );
        assert_eq!(
            get(&f, "/api/v1/files/1/subtitles", false).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn serves_text_tracks_as_webvtt_behind_the_stream_token() {
        let f = fixture().await;
        let token = stream_token(&f).await;

        let (status, content_type, body) = get(
            &f,
            &format!("/api/v1/stream/{token}/subtitles/s2.vtt"),
            false,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("text/vtt; charset=utf-8"));
        let embedded = String::from_utf8(body).unwrap();
        assert!(
            embedded.starts_with("WEBVTT") && embedded.contains("Hello"),
            "{embedded}"
        );

        let (_, _, body) = get(
            &f,
            &format!("/api/v1/stream/{token}/subtitles/xed0587fb.vtt"),
            false,
        )
        .await;
        let external = String::from_utf8(body).unwrap();
        assert!(
            external.contains("00:00.500 --> 00:01.500") && external.contains("Hi there"),
            "{external}"
        );
    }

    #[tokio::test]
    async fn refuses_unknown_tracks_picture_tracks_and_bad_links() {
        let f = fixture().await;
        let token = stream_token(&f).await;
        for track in [
            "s0.vtt",
            "s9.vtt",
            "x00000000.vtt",
            "s2.srt",
            "y0.vtt",
            "../x.vtt",
        ] {
            let uri = format!("/api/v1/stream/{token}/subtitles/{track}");
            assert_eq!(
                get(&f, &uri, false).await.0,
                StatusCode::NOT_FOUND,
                "{track}"
            );
        }
        assert_eq!(
            get(&f, "/api/v1/stream/mlt_x/subtitles/s2.vtt", false)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            get(&f, "/api/v1/stream/mls_unknown/subtitles/s2.vtt", false)
                .await
                .0,
            StatusCode::NOT_FOUND
        );

        // A picture track (PGS), as ffprobe would describe it.
        let (size,): (i64,) = sqlx::query_as("SELECT size FROM media_files WHERE id = 1")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let info = json!({ "container": "matroska,webm", "duration_seconds": 2.0, "bit_rate": null,
            "video": [], "audio": [],
            "subtitles": [{ "index": 3, "codec": "hdmv_pgs_subtitle", "language": "eng", "title": null,
                            "default": false, "forced": false, "text": false }] });
        sqlx::query("INSERT OR REPLACE INTO media_probes (file_id, size, modified_at, probed_at, info) VALUES (1, ?, 1, 1, ?)")
            .bind(size)
            .bind(info.to_string())
            .execute(&f.pool)
            .await
            .unwrap();
        let (status, _, body) = get(
            &f,
            &format!("/api/v1/stream/{token}/subtitles/s3.vtt"),
            false,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(String::from_utf8(body).unwrap().contains("burn them in"));

        sqlx::query("DELETE FROM tokens WHERE id = ?")
            .bind(f.token_id)
            .execute(&f.pool)
            .await
            .unwrap();
        let uri = format!("/api/v1/stream/{token}/subtitles/xed0587fb.vtt");
        assert_eq!(
            get(&f, &uri, false).await.0,
            StatusCode::NOT_FOUND,
            "signing out ends it"
        );
    }

    #[tokio::test]
    async fn lists_and_serves_machine_made_subtitles_marked_as_such() {
        let f = fixture().await;
        let (size,): (i64,) = sqlx::query_as("SELECT size FROM media_files WHERE id = 1")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let made = "WEBVTT\n\nNOTE Machine-made by speech-to-text-1\n\n00:00.500 --> 00:01.500\nHello there\n";
        let kept =
            crate::local_ai::subtitles::making::path(&f._dir.path().join("cache"), 1, size, 1);
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        std::fs::write(&kept, made).unwrap();
        sqlx::query(
            "INSERT INTO machine_subtitles (file_id, size, modified_at, outcome, model, language,
                 cues, error, made_at) VALUES (1, ?, 1, 'made', 'speech-to-text-1', 'en', 1, NULL, 0)",
        )
        .bind(size)
        .execute(&f.pool)
        .await
        .unwrap();
        let track = crate::local_ai::subtitles::track_id("speech:en");
        assert!(track.starts_with('m') && track.len() == 9, "{track}");

        let (status, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(status, StatusCode::OK);
        let tracks: Vec<Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(tracks.len(), 3, "{tracks:?}");
        assert_eq!(
            tracks[2],
            json!({ "track": track, "source": "external", "codec": "webvtt", "language": "en",
                    "title": "Machine-made", "default": false, "forced": false,
                    "hearing_impaired": false, "text": true, "file": null, "encoding": null,
                    "ass": true, "ass_url": format!("subtitles/{track}.ass"), "machine_made": true })
        );
        assert!(
            tracks[..2].iter().all(|t| t.get("machine_made").is_none()),
            "only machine-made ones are marked: {tracks:?}"
        );

        let token = stream_token(&f).await;
        let uri = format!("/api/v1/stream/{token}/subtitles/{track}.vtt");
        let (status, content_type, body) = get(&f, &uri, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("text/vtt; charset=utf-8"));
        assert_eq!(String::from_utf8(body).unwrap(), made);
        for other in ["m00000000.vtt", "m.vtt"] {
            let uri = format!("/api/v1/stream/{token}/subtitles/{other}");
            assert_eq!(
                get(&f, &uri, false).await.0,
                StatusCode::NOT_FOUND,
                "{other}"
            );
        }

        // Made for another version of the file: neither listed nor served.
        sqlx::query("UPDATE machine_subtitles SET size = size + 1")
            .execute(&f.pool)
            .await
            .unwrap();
        let (_, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(
            serde_json::from_slice::<Vec<Value>>(&body).unwrap().len(),
            2
        );
        assert_eq!(
            get(&f, &uri_of(&token, &track), false).await.0,
            StatusCode::NOT_FOUND
        );

        // Made for this version, but its file has gone: not listed.
        sqlx::query("UPDATE machine_subtitles SET size = size - 1")
            .execute(&f.pool)
            .await
            .unwrap();
        std::fs::remove_file(&kept).unwrap();
        let (_, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(
            serde_json::from_slice::<Vec<Value>>(&body).unwrap().len(),
            2
        );
        assert_eq!(
            get(&f, &uri_of(&token, &track), false).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn lists_and_serves_fetched_styled_subtitles_with_their_fonts() {
        use crate::styled_subtitles::{Kept, KeptFont};
        let f = fixture().await;
        let (size,): (i64,) = sqlx::query_as("SELECT size FROM media_files WHERE id = 1")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let cache = f._dir.path().join("cache");
        let script = "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\n\
                      Format: Name, Fontname, Fontsize, Alignment\nStyle: Default,Some Sans,60,2\n\n\
                      [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, \
                      Effect, Text\n\
                      Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Line 3, with a comma\n"
            .to_owned();
        let font = b"\x00\x01\x00\x00a font".to_vec();
        let kept = Kept {
            file_id: 1,
            size,
            modified_at: 1,
            language: "en".into(),
            source: "feed.example.org".into(),
            release: "[Group] Clip - 01 (1080p)".into(),
            fitted_by: "subtitles".into(),
            pieces: Vec::new(),
            lines: 300,
            matched: 290,
            fonts: vec![KeptFont {
                file_name: "Some Sans.ttf".into(),
                mime_type: "font/ttf".into(),
                size: font.len() as u64,
            }],
            fetched_at: 5,
        };
        crate::styled_subtitles::keep(&f.pool, &cache, &kept, &script, std::slice::from_ref(&font))
            .await
            .unwrap();
        let track = crate::styled_subtitles::track_id("en");
        assert!(track.starts_with('f') && track.len() == 9, "{track}");

        let (status, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(status, StatusCode::OK);
        let tracks: Vec<Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(tracks.len(), 3, "{tracks:?}");
        assert_eq!(
            tracks[2],
            json!({ "track": track, "source": "external", "codec": "ass", "language": "en",
                    "title": "Styled, fetched", "default": false, "forced": false,
                    "hearing_impaired": false, "text": true, "file": null, "encoding": "UTF-8",
                    "ass": true, "ass_url": format!("subtitles/{track}.ass"),
                    "fetched": { "from": "feed.example.org",
                                 "release": "[Group] Clip - 01 (1080p)", "fetched_at": 5 } })
        );

        let token = stream_token(&f).await;
        let uri = format!("/api/v1/stream/{token}/subtitles/{track}.ass");
        let (status, content_type, body) = get(&f, &uri, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("text/x-ass; charset=UTF-8"));
        assert_eq!(String::from_utf8(body).unwrap(), script);
        let uri = format!("/api/v1/stream/{token}/subtitles/{track}.vtt");
        let (status, _, body) = get(&f, &uri, false).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            String::from_utf8(body)
                .unwrap()
                .contains("Line 3, with a comma")
        );

        let (status, _, body) = get(&f, &format!("/api/v1/stream/{token}/fonts"), false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!([{ "id": 90000, "file_name": "Some Sans.ttf", "mime_type": "font/ttf",
                     "size": font.len(), "url": format!("/api/v1/stream/{token}/fonts/90000") }])
        );
        let (status, content_type, body) =
            get(&f, &format!("/api/v1/stream/{token}/fonts/90000"), false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("font/ttf"));
        assert_eq!(body, font);
        let uri = format!("/api/v1/stream/{token}/fonts/90001");
        assert_eq!(get(&f, &uri, false).await.0, StatusCode::NOT_FOUND);

        // Removed: neither listed nor served.
        assert!(
            crate::styled_subtitles::remove(&f.pool, &cache, 1)
                .await
                .unwrap()
        );
        let (_, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert_eq!(
            serde_json::from_slice::<Vec<Value>>(&body).unwrap().len(),
            2
        );
        let uri = format!("/api/v1/stream/{token}/subtitles/{track}.ass");
        assert_eq!(get(&f, &uri, false).await.0, StatusCode::NOT_FOUND);
        let uri = format!("/api/v1/stream/{token}/fonts/90000");
        assert_eq!(get(&f, &uri, false).await.0, StatusCode::NOT_FOUND);
    }

    fn uri_of(token: &str, track: &str) -> String {
        format!("/api/v1/stream/{token}/subtitles/{track}.vtt")
    }

    async fn ask(f: &Fixture, body: Value) -> (StatusCode, Value) {
        let request = Request::post("/api/v1/files/1/subtitles/translate")
            .header(header::AUTHORIZATION, format!("Bearer {}", f.token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = f.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn a_subtitle_is_translated_only_when_asked_and_turned_on() {
        let f = fixture().await;
        let english = json!({ "track": "s2", "language": "en" });
        assert_eq!(
            ask(&f, english.clone()).await.0,
            StatusCode::CONFLICT,
            "off"
        );
        sqlx::raw_sql(
            "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
                 ('MELETE_LOCAL_AI_TRANSLATION', 'on', 0)",
        )
        .execute(&f.pool)
        .await
        .unwrap();
        if !crate::local_ai::BUILT {
            // Without the local AI nothing could translate it.
            assert_eq!(ask(&f, english).await.0, StatusCode::CONFLICT);
            return;
        }
        for (body, why) in [
            (json!({ "track": "s9", "language": "en" }), "no such track"),
            (
                json!({ "track": "s2", "language": "fr" }),
                "in French already",
            ),
            (
                json!({ "track": "s2", "language": "de" }),
                "no model for it",
            ),
            (
                json!({ "track": "s2", "language": "english" }),
                "not a code",
            ),
        ] {
            let (status, said) = ask(&f, body).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {said}");
        }
        let (_, said) = ask(&f, json!({ "track": "s2", "language": "de" })).await;
        assert!(
            said.to_string().contains("only into en"),
            "says what it can translate into: {said}"
        );

        let track = crate::local_ai::subtitles::track_id("translated:en");
        let (status, said) = ask(&f, english.clone()).await;
        assert_eq!(status, StatusCode::OK, "{said}");
        assert_eq!(
            said,
            json!({ "track": track, "language": "en", "state": "waiting", "error": null })
        );
        let (from, model, state): (String, String, String) = sqlx::query_as(
            "SELECT source_language, model, state FROM machine_translations
              WHERE file_id = 1 AND language = 'en'",
        )
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(
            (from.as_str(), model.as_str(), state.as_str()),
            ("fr", "translation-fr-en-1", "waiting")
        );
        let (_, _, tracks) = get(&f, "/api/v1/files/1/subtitles", true).await;
        assert!(
            serde_json::from_slice::<Vec<Value>>(&tracks).unwrap().len() == 2,
            "not listed until it's made"
        );

        // Made, as the background task leaves it: listed and served as machine-made.
        let (size,): (i64,) = sqlx::query_as("SELECT size FROM media_files WHERE id = 1")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let made = "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHello\n\n";
        let kept =
            crate::local_ai::translating::path(&f._dir.path().join("cache"), (1, size, 1), "en");
        std::fs::write(&kept, made).unwrap();
        sqlx::query("UPDATE machine_translations SET state = 'made', cues = 1, made_at = 1")
            .execute(&f.pool)
            .await
            .unwrap();
        let (_, _, body) = get(&f, "/api/v1/files/1/subtitles", true).await;
        let tracks: Vec<Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            tracks[2],
            json!({ "track": track, "source": "external", "codec": "webvtt", "language": "en",
                    "title": "Machine-translated", "default": false, "forced": false,
                    "hearing_impaired": false, "text": true, "file": null, "encoding": null,
                    "ass": true, "ass_url": format!("subtitles/{track}.ass"), "machine_made": true })
        );
        let token = stream_token(&f).await;
        let (status, _, body) = get(&f, &uri_of(&token, &track), false).await;
        assert_eq!(
            (status, String::from_utf8(body).unwrap().as_str()),
            (StatusCode::OK, made)
        );
        assert_eq!(ask(&f, english).await.1["state"], "made");

        // A file beside the video, in English, can go into French.
        let (status, said) = ask(&f, json!({ "track": "xed0587fb", "language": "fra" })).await;
        assert_eq!(
            (status, said["language"].as_str()),
            (StatusCode::OK, Some("fr"))
        );
    }

    #[tokio::test]
    async fn how_translations_stand_is_read_without_asking_again() {
        let f = fixture().await;
        sqlx::raw_sql(
            "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
                 ('MELETE_LOCAL_AI_TRANSLATION', 'on', 0)",
        )
        .execute(&f.pool)
        .await
        .unwrap();
        let stands = |f: &Fixture| {
            let (app, token) = (f.app.clone(), f.token.clone());
            async move {
                let request = Request::get("/api/v1/files/1/subtitles/translations")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap();
                let response = app.oneshot(request).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let body = response.into_body().collect().await.unwrap().to_bytes();
                serde_json::from_slice::<Value>(&body).unwrap()
            }
        };
        assert_eq!(stands(&f).await, json!([]));
        let request = Request::get("/api/v1/files/99/subtitles/translations")
            .header(header::AUTHORIZATION, format!("Bearer {}", f.token))
            .body(Body::empty())
            .unwrap();
        let response = f.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        if !crate::local_ai::BUILT {
            return;
        }
        let user: i64 = sqlx::query_scalar("SELECT user_id FROM tokens WHERE id = ?")
            .bind(f.token_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let shown = std::sync::atomic::AtomicBool::new(false);
        let everyone = crate::access::Access::everything();
        let event = || translate::event(&f.pool, (user, &everyone), 0, &shown);
        assert_eq!(event().await.unwrap(), None, "nothing asked, nothing sent");

        let (status, _) = ask(&f, json!({ "track": "s2", "language": "en" })).await;
        assert_eq!(status, StatusCode::OK);
        let waiting = json!([{ "file": 1, "track": null, "from_track": "s2", "language": "en",
                               "from_language": "fr", "state": "waiting", "error": null,
                               "lines_done": null, "lines_total": null }]);
        assert_eq!(stands(&f).await, waiting);
        let sent: Value = serde_json::from_str(&event().await.unwrap().unwrap()).unwrap();
        assert_eq!(sent, waiting);

        sqlx::query(
            "UPDATE machine_translations SET state = 'made', cues = 1, made_at = 5,
                 lines_done = 1, lines_total = 1",
        )
        .execute(&f.pool)
        .await
        .unwrap();
        let track = crate::local_ai::subtitles::track_id("translated:en");
        let made = stands(&f).await;
        assert_eq!(
            (&made[0]["state"], &made[0]["track"], &made[0]["lines_done"]),
            (&json!("made"), &json!(track), &json!(1))
        );
        // Settled before the stream opened: no longer sent, and `[]` once something was.
        let later = translate::event(&f.pool, (user, &everyone), 6, &shown).await;
        assert_eq!(later.unwrap().as_deref(), Some("[]"));
        let fresh = std::sync::atomic::AtomicBool::new(false);
        let opened_later = translate::event(&f.pool, (user, &everyone), 6, &fresh).await;
        assert_eq!(opened_later.unwrap(), None);
    }
}
