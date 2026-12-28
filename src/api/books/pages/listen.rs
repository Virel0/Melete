//! An audiobook for the apps: its manifest in the Readium Audiobook shape (its parts in order
//! with their lengths, its chapters as places in them), each part served as it is with ranges,
//! and, for players that can't send a header, links to a part that carry their own token, as
//! music's stream links do (a day long, ended with the session that asked, the person's access
//! checked again on every request). Only for audiobooks the person may see. Every manifest also
//! links the same work's editions in libraries of other kinds, so a reader can move between an
//! ebook and its audiobook.

use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower_http::services::ServeFile;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::super::super::playback::{
    MAX_STREAMS_PER_TOKEN, STREAM_LIFETIME, STREAM_PREFIX, holder_access, resolve,
};
use super::{Edition, Link, Pages, SERVED, edition, edition_seen_with, not_found};
use crate::auth;
use crate::db::unix_now;

/// Audiobooks a session or key keeps stream links to; asking for a part of another drops the
/// links to the one it asked about least recently.
const MOST_STREAMED_BOOKS: i64 = 3;

/// Whether an edition of `format` is an audiobook.
pub(super) fn is_audio(format: &str) -> bool {
    matches!(
        format,
        "m4b" | "m4a" | "mp3" | "ogg" | "opus" | "flac" | "audio"
    )
}

/// An audio file's MIME type, by its extension.
fn content_type(file: &str) -> &'static str {
    let extension = file.rsplit_once('.').map_or("", |(_, e)| e);
    match extension.to_ascii_lowercase().as_str() {
        "m4b" | "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// A part's file name: `audio/a000.m4b` for the first, with its own file's extension.
pub(super) fn part_file(number: usize, file: &str) -> String {
    let extension = file
        .rsplit_once('.')
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    format!("audio/a{number:03}.{extension}")
}

/// A part as stored: its path in the edition's folder ("" for the edition's own file), its
/// length and its file on disk relative to the library.
pub(super) struct Part {
    number: usize,
    duration: f64,
    rel_path: String,
}

/// The part `href` names (`audio/a000.m4b`, exactly as the manifest lists it).
pub(super) async fn part(
    pool: &SqlitePool,
    edition: &Edition,
    href: &str,
) -> Result<Option<Part>, ApiError> {
    let Some(number) = href
        .strip_prefix("audio/a")
        .and_then(|rest| rest.split_once('.'))
        .map(|(digits, _)| digits)
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|d| d.parse::<usize>().ok())
    else {
        return Ok(None);
    };
    let Ok(stored) = i64::try_from(number) else {
        return Ok(None);
    };
    let row: Option<(String, f64)> = sqlx::query_as(
        "SELECT name, duration_seconds FROM book_audio_parts WHERE edition_id = ? AND number = ?",
    )
    .bind(edition.id)
    .bind(stored)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(name, duration)| {
        let rel_path = match name.as_str() {
            "" => edition.rel_path.clone(),
            name => format!("{}/{name}", edition.rel_path),
        };
        (part_file(number, &rel_path) == href).then_some(Part {
            number,
            duration,
            rel_path,
        })
    }))
}

/// The links to the same work's editions in libraries of other kinds that the person may see:
/// an audiobook's ebooks, an ebook's audiobooks.
pub(super) async fn alternates(
    pool: &SqlitePool,
    current: &CurrentUser,
    id: i64,
) -> Result<Vec<Link>, ApiError> {
    let others: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT e.id, e.format FROM book_editions s
         JOIN libraries sl ON sl.id = s.library_id
         JOIN book_editions e ON e.work_id = s.work_id AND e.id <> s.id
         JOIN libraries l ON l.id = e.library_id AND l.kind <> sl.kind
         WHERE s.id = ? AND e.missing_since IS NULL AND e.drm = 0 AND e.read_error IS NULL
           AND {SERVED} AND {}
         ORDER BY e.id",
        current.access.edition_sql("e")
    )))
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(others
        .into_iter()
        .map(|(other, format)| Link {
            rel: "alternate",
            href: format!("../{other}/manifest.json").into(),
            media_type: match format.as_str() {
                "epub" => "application/webpub+json",
                format if is_audio(format) => "application/audiobook+json",
                _ => "application/divina+json",
            },
        })
        .collect())
}

#[derive(Debug, Serialize)]
struct AudiobookManifest {
    #[serde(rename = "@context")]
    context: &'static str,
    metadata: Value,
    links: Vec<Link>,
    #[serde(rename = "readingOrder")]
    reading_order: Vec<Value>,
    toc: Vec<Value>,
}

/// The manifest of `edition`, an audiobook: its parts and chapters as the scan found them.
pub(super) async fn manifest(
    state: &Pages,
    edition: Edition,
    alternates: Vec<Link>,
) -> Result<Response, ApiError> {
    let parts: Vec<(String, f64)> = sqlx::query_as(
        "SELECT name, duration_seconds FROM book_audio_parts WHERE edition_id = ? ORDER BY number",
    )
    .bind(edition.id)
    .fetch_all(&state.pool)
    .await?;
    if parts.is_empty() {
        return Err(not_found());
    }
    let chapters: Vec<(Option<String>, i64, f64, f64)> = sqlx::query_as(
        "SELECT title, part, start_seconds, duration_seconds FROM book_audio_chapters
         WHERE edition_id = ? ORDER BY number",
    )
    .bind(edition.id)
    .fetch_all(&state.pool)
    .await?;
    let people: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.role, p.name FROM book_credits c JOIN book_people p ON p.id = c.person_id
         WHERE c.edition_id = ? AND c.role IN ('author', 'narrator') ORDER BY c.role, c.position",
    )
    .bind(edition.id)
    .fetch_all(&state.pool)
    .await?;
    let named = |role: &str| -> Vec<String> {
        people
            .iter()
            .filter(|(r, _)| r == role)
            .map(|(_, name)| name.clone())
            .collect()
    };
    let hrefs: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(number, (name, _))| match name.as_str() {
            "" => part_file(number, &edition.rel_path),
            name => part_file(number, name),
        })
        .collect();
    let reading_order = parts
        .iter()
        .zip(&hrefs)
        .map(|((name, duration), href)| {
            json!({
                "href": href,
                "type": content_type(if name.is_empty() { &edition.rel_path } else { name }),
                "duration": duration,
            })
        })
        .collect();
    let toc = chapters
        .into_iter()
        .filter_map(|(title, part, start, duration)| {
            let href = hrefs.get(usize::try_from(part).ok()?)?;
            Some(json!({
                "href": format!("{href}#t={start}"),
                "title": title.unwrap_or_else(|| edition.title.clone()),
                "duration": duration,
            }))
        })
        .collect();
    let authors = named("author");
    let metadata = json!({
        "@type": "http://schema.org/Audiobook",
        "conformsTo": "https://readium.org/webpub-manifest/profiles/audiobook",
        "title": edition.title,
        "author": authors.first(),
        "authors": authors,
        "narrators": named("narrator"),
        "series": edition.series,
        "position": edition.series_order.filter(|n| n.fract() == 0.0 && n.abs() < 1e12)
            .map(|n| n as i64),
        "number": edition.series_number,
        "published": edition.published.as_deref().and_then(|p| p.get(..4))
            .and_then(|y| y.parse::<i64>().ok()),
        "language": edition.language,
        "duration": parts.iter().map(|(_, d)| d).sum::<f64>(),
        "numberOfParts": parts.len(),
    });
    let mut links = vec![Link {
        rel: "self",
        href: "manifest.json".into(),
        media_type: "application/audiobook+json",
    }];
    links.extend(alternates);
    Ok(Json(AudiobookManifest {
        context: "https://readium.org/webpub-manifest/context.jsonld",
        metadata,
        links,
        reading_order,
        toc,
    })
    .into_response())
}

/// The audiobook `id` the person may hear, and its part `file`; a 404 for anything else.
async fn audiobook_part(
    state: &Pages,
    current: &CurrentUser,
    id: i64,
    file: &str,
) -> Result<(Edition, Part), ApiError> {
    let edition = edition(&state.pool, current, id)
        .await?
        .filter(|e| is_audio(&e.format))
        .ok_or_else(not_found)?;
    let part = part(&state.pool, &edition, &format!("audio/{file}"))
        .await?
        .ok_or_else(not_found)?;
    Ok((edition, part))
}

/// Serves the file at `rel_path` in the library at `root` as it is, ranges and all.
async fn serve(root: &str, rel_path: &str, request: Request) -> Result<Response, ApiError> {
    let path = resolve(root, rel_path).await?;
    let mut response = ServeFile::new(path)
        .try_call(request)
        .await?
        .map(axum::body::Body::new);
    if response.status().is_success() {
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(content_type(rel_path)),
        );
    }
    Ok(response)
}

/// `GET /api/v1/books/editions/{id}/audio/{file}`: an audiobook's part, as it is.
pub(in crate::api::books) async fn audio(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    let (edition, part) = audiobook_part(&state, &current, id, &file).await?;
    serve(&edition.root, &part.rel_path, request).await
}

/// `POST /api/v1/books/editions/{id}/audio/{file}/play`: a link to the part that carries its
/// own token.
pub(in crate::api::books) async fn play(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
) -> Result<Json<Value>, ApiError> {
    let (_, part) = audiobook_part(&state, &current, id, &file).await?;
    let now = unix_now();
    sqlx::query("DELETE FROM book_streams WHERE expires_at <= ?")
        .bind(now)
        .execute(&state.pool)
        .await?;
    let token = auth::random_token(STREAM_PREFIX)?;
    let expires_at = now + STREAM_LIFETIME;
    sqlx::query(
        "INSERT INTO book_streams (token_hash, token_id, edition_id, part, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(auth::token_hash(&token))
    .bind(current.token_id)
    .bind(id)
    .bind(i64::try_from(part.number).map_err(anyhow::Error::from)?)
    .bind(now)
    .bind(expires_at)
    .execute(&state.pool)
    .await?;
    // A device that asks again and again keeps only its latest links: for each of its latest
    // few audiobooks, one for every part and music's number besides, so a player can hold a
    // link to each part of a book of hundreds.
    sqlx::query(
        "DELETE FROM book_streams WHERE token_id = ?1 AND (
             edition_id NOT IN (SELECT edition_id FROM book_streams WHERE token_id = ?1
                 GROUP BY edition_id ORDER BY max(id) DESC LIMIT ?2)
             OR (edition_id = ?3 AND id NOT IN (SELECT id FROM book_streams
                 WHERE token_id = ?1 AND edition_id = ?3 ORDER BY id DESC
                 LIMIT ?4 + (SELECT count(*) FROM book_audio_parts WHERE edition_id = ?3))))",
    )
    .bind(current.token_id)
    .bind(MOST_STREAMED_BOOKS)
    .bind(id)
    .bind(MAX_STREAMS_PER_TOKEN)
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({
        "stream_url": format!("/api/v1/books/stream/{token}"),
        "expires_at": expires_at,
        "content_type": content_type(&part.rel_path),
        "duration_seconds": part.duration,
    })))
}

/// `GET /api/v1/books/stream/{token}`: the part a link names, while the person who asked for
/// it may still hear it.
pub(in crate::api::books) async fn stream(
    State(state): State<Pages>,
    UrlPath(token): UrlPath<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let gone = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "this stream link is unknown or has expired; ask to play again",
        )
    };
    if !token.starts_with(STREAM_PREFIX) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "not a stream link"));
    }
    let row: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT token_id, edition_id, part FROM book_streams
         WHERE token_hash = ? AND expires_at > ?",
    )
    .bind(auth::token_hash(&token))
    .bind(unix_now())
    .fetch_optional(&state.pool)
    .await?;
    let Some((token_id, id, number)) = row else {
        return Err(gone());
    };
    let Some(access) = holder_access(&state.pool, token_id).await? else {
        return Err(gone());
    };
    let Some(edition) = edition_seen_with(&state.pool, &access, id).await? else {
        return Err(gone());
    };
    let name: Option<String> =
        sqlx::query_scalar("SELECT name FROM book_audio_parts WHERE edition_id = ? AND number = ?")
            .bind(id)
            .bind(number)
            .fetch_optional(&state.pool)
            .await?;
    let rel_path = match name.as_deref() {
        None => return Err(gone()),
        Some("") => edition.rel_path.clone(),
        Some(name) => format!("{}/{name}", edition.rel_path),
    };
    serve(&edition.root, &rel_path, request).await
}
