//! An ebook and its audiobooks as one, for the reader apps: which recordings of a book can be
//! switched to at the same sentence, and when each sentence of a chapter is read
//! (`crate::books::read_along`). Both the ebook and the audiobook must be ones the person may see.

use std::collections::HashMap;

use axum::extract::{Path as UrlPath, State};
use axum::{Extension, Json};
use serde::Serialize;
use sqlx::SqlitePool;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::text::{book, chapter_file, chapter_number};
use super::{Edition, Pages, edition, listen, not_found};

/// An ebook's recordings.
#[derive(Debug, Serialize)]
pub(in crate::api::books) struct ReadAlong {
    audiobooks: Vec<Recording>,
}

/// One recording of the book.
#[derive(Debug, Serialize)]
struct Recording {
    /// The audiobook's edition id, as text.
    id: String,
    /// `ready`, `listening`, `waiting`, `another_text`, `failed` or `off`.
    state: &'static str,
    /// How much of it has been listened to, from 0 to 1.
    heard: f64,
    /// The book's sentences, and how many of them are read aloud; 0 until it's ready.
    sentences: i64,
    timed: i64,
    /// Where each chapter that's read aloud starts, in reading order.
    chapters: Vec<Start>,
}

#[derive(Debug, Serialize)]
struct Start {
    /// The chapter, as the ebook's manifest names it.
    href: String,
    /// The part it's first read in, as the audiobook's manifest names it, and when.
    audio: String,
    from: f64,
}

/// A chapter's sentences.
#[derive(Debug, Serialize)]
pub(in crate::api::books) struct Chapter {
    sentences: Vec<Sentence>,
}

#[derive(Debug, Serialize)]
struct Sentence {
    /// The chapter's block it's in.
    block: usize,
    /// Its first character in the block's text and the one after its last.
    start: usize,
    end: usize,
    audio: String,
    from: f64,
    to: f64,
}

/// `GET /api/v1/books/editions/{id}/read-along`.
pub(in crate::api::books) async fn recordings(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<ReadAlong>, ApiError> {
    let ebook = book(&state, &current, id).await?;
    let on = crate::local_ai::BUILT
        && crate::books::read_along::wanted(&state.pool)
            .await?
            .is_some();
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT a.id FROM book_editions e JOIN book_editions a ON a.work_id = e.work_id
           JOIN libraries l ON l.id = a.library_id AND l.kind = 'audiobooks'
          WHERE e.id = ? ORDER BY a.id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut audiobooks = Vec::new();
    for id in ids {
        if let Some(audiobook) = audiobook(&state.pool, &current, id).await? {
            audiobooks.push(recording(&state.pool, &ebook, &audiobook, on).await?);
        }
    }
    Ok(Json(ReadAlong { audiobooks }))
}

/// The audiobook `id`, when it's one the person may see.
async fn audiobook(
    pool: &SqlitePool,
    current: &CurrentUser,
    id: i64,
) -> Result<Option<Edition>, ApiError> {
    Ok(edition(pool, current, id)
        .await?
        .filter(|e| listen::is_audio(&e.format)))
}

/// Where reading along stands for `ebook` in `audiobook`, while it's `on` or not.
async fn recording(
    pool: &SqlitePool,
    ebook: &Edition,
    audiobook: &Edition,
    on: bool,
) -> Result<Recording, ApiError> {
    let answer = |state, heard| Recording {
        id: audiobook.id.to_string(),
        state,
        heard,
        sentences: 0,
        timed: 0,
        chapters: Vec::new(),
    };
    if let Some((sentences, timed)) = matched(pool, ebook, audiobook).await? {
        let state = if timed > 0 { "ready" } else { "another_text" };
        return Ok(Recording {
            sentences,
            timed,
            chapters: starts(pool, ebook, audiobook).await?,
            ..answer(state, 1.0)
        });
    }
    let hearing: Option<(String, f64)> = sqlx::query_as(
        "SELECT h.state, min(1.0, coalesce((h.seconds + (SELECT total(p.duration_seconds)
                    FROM book_audio_parts p WHERE p.edition_id = h.edition_id
                     AND p.number < h.part))
                 / nullif((SELECT total(p.duration_seconds) FROM book_audio_parts p
                            WHERE p.edition_id = h.edition_id), 0), 0.0))
           FROM audiobook_hearing h WHERE h.edition_id = ? AND h.size = ? AND h.modified_at = ?",
    )
    .bind(audiobook.id)
    .bind(audiobook.size)
    .bind(audiobook.modified_at)
    .fetch_optional(pool)
    .await?;
    Ok(match hearing {
        Some((state, heard)) if state == "failed" => answer("failed", heard),
        Some((_, heard)) if on && heard > 0.0 => answer("listening", heard),
        Some((_, heard)) => answer(if on { "waiting" } else { "off" }, heard),
        None => answer(if on { "waiting" } else { "off" }, 0.0),
    })
}

/// How many sentences `ebook` has and how many are read in `audiobook`, when the two have been
/// matched as their files are now.
async fn matched(
    pool: &SqlitePool,
    ebook: &Edition,
    audiobook: &Edition,
) -> Result<Option<(i64, i64)>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT r.sentences, r.timed FROM read_along r
           JOIN audiobook_hearing h ON h.edition_id = r.audiobook_id
          WHERE r.ebook_id = ? AND r.audiobook_id = ? AND r.ebook_size = ?
            AND r.ebook_modified_at = ? AND h.size = ? AND h.modified_at = ?",
    )
    .bind(ebook.id)
    .bind(audiobook.id)
    .bind(ebook.size)
    .bind(ebook.modified_at)
    .bind(audiobook.size)
    .bind(audiobook.modified_at)
    .fetch_optional(pool)
    .await?)
}

/// What each of an audiobook's parts is called in its manifest.
async fn parts(pool: &SqlitePool, audiobook: &Edition) -> Result<HashMap<i64, String>, ApiError> {
    let names: Vec<(i64, String)> =
        sqlx::query_as("SELECT number, name FROM book_audio_parts WHERE edition_id = ?")
            .bind(audiobook.id)
            .fetch_all(pool)
            .await?;
    names
        .into_iter()
        .map(|(number, name)| {
            let file = if name.is_empty() {
                &audiobook.rel_path
            } else {
                &name
            };
            Ok((number, listen::part_file(usize::try_from(number)?, file)))
        })
        .collect()
}

/// Where each chapter that's read aloud starts.
async fn starts(
    pool: &SqlitePool,
    ebook: &Edition,
    audiobook: &Edition,
) -> Result<Vec<Start>, ApiError> {
    let parts = parts(pool, audiobook).await?;
    let rows: Vec<(i64, i64, f64)> = sqlx::query_as(
        "SELECT chapter, sentences ->> '$[0][3]', CAST(sentences ->> '$[0][4]' AS REAL)
           FROM read_along_chapters WHERE ebook_id = ? AND audiobook_id = ? ORDER BY chapter",
    )
    .bind(ebook.id)
    .bind(audiobook.id)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .filter_map(|(chapter, part, from)| Some((chapter, parts.get(&part)?.clone(), from)))
        .map(|(chapter, audio, from)| {
            Ok(Start {
                href: chapter_file(usize::try_from(chapter)?),
                audio,
                from,
            })
        })
        .collect()
}

/// `GET /api/v1/books/editions/{id}/read-along/{audiobook}/{file}`: when each sentence of a
/// chapter (`c000.json`) is read; empty for a chapter that isn't.
pub(in crate::api::books) async fn chapter(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, audio, file)): UrlPath<(i64, i64, String)>,
) -> Result<Json<Chapter>, ApiError> {
    let ebook = book(&state, &current, id).await?;
    let audiobook = audiobook(&state.pool, &current, audio)
        .await?
        .ok_or_else(not_found)?;
    let number = chapter_number(&format!("chapters/{file}"))
        .and_then(|n| i64::try_from(n).ok())
        .ok_or_else(not_found)?;
    let there: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM book_chapters WHERE edition_id = ? AND number = ?)",
    )
    .bind(id)
    .bind(number)
    .fetch_one(&state.pool)
    .await?;
    if !there || matched(&state.pool, &ebook, &audiobook).await?.is_none() {
        return Err(not_found());
    }
    let kept: Option<String> = sqlx::query_scalar(
        "SELECT sentences FROM read_along_chapters
         WHERE ebook_id = ? AND audiobook_id = ? AND chapter = ?",
    )
    .bind(id)
    .bind(audio)
    .bind(number)
    .fetch_optional(&state.pool)
    .await?;
    let kept: Vec<(usize, usize, usize, i64, f64, f64)> =
        kept.map_or_else(|| Ok(Vec::new()), |k| serde_json::from_str(&k))?;
    let parts = parts(&state.pool, &audiobook).await?;
    let sentences = kept
        .into_iter()
        .filter_map(|(block, start, end, part, from, to)| {
            Some(Sentence {
                block,
                start,
                end,
                audio: parts.get(&part)?.clone(),
                from,
                to,
            })
        })
        .collect();
    Ok(Json(Chapter { sentences }))
}
