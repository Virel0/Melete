//! An edition's file, cover and pages for the OPDS catalogues: the file as it is in the library,
//! with byte ranges so a download can resume, and its cover and pages as the reader apps get
//! them. Only for editions the reading key's person may see, and only files a catalogue lists.

use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use tower_http::services::ServeFile;

use super::super::super::ApiError;
use super::super::super::auth::Reader;
use super::super::opds::{encoded, media_type};
use super::{
    Asked, COVER_WIDTH, Pages, bounds, draw, edition_seen_with, not_found, page, page_file,
};

/// `GET /api/v1/books/opds/editions/{id}/download`: the edition's file, named for its title.
pub(in crate::api::books) async fn download(
    State(state): State<Pages>,
    axum::Extension(reader): axum::Extension<Reader>,
    UrlPath(id): UrlPath<i64>,
    request: Request,
) -> Result<Response, ApiError> {
    let Some(edition) = edition_seen_with(&state.pool, &reader.access, id).await? else {
        return Err(not_found());
    };
    let Some(media_type) = media_type(&edition.format) else {
        return Err(not_found());
    };
    let path = super::super::super::playback::resolve(&edition.root, &edition.rel_path).await?;
    let mut response = ServeFile::new(path).try_call(request).await?.map(Body::new);
    if response.status().is_success() {
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
        if let Ok(value) = disposition(&edition.title, &edition.format).parse() {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
    }
    Ok(response)
}

/// A download's `Content-Disposition`: the title as the file's name, plainly for readers that
/// take only ASCII (anything else, and quotes and slashes, as `_`) and exactly as RFC 6266's
/// `filename*`.
pub(in crate::api::books) fn disposition(title: &str, format: &str) -> String {
    let plain: String = title
        .chars()
        .map(|c| match c {
            ' ' | '-' | '.' | ',' | '(' | ')' | '\'' | '!' | '&' => c,
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        })
        .collect();
    let plain = plain.trim_matches(|c| c == '.' || c == ' ');
    let plain = if plain.is_empty() { "book" } else { plain };
    format!(
        "attachment; filename=\"{plain}.{format}\"; filename*=UTF-8''{}.{format}",
        encoded(title)
    )
}

/// `GET /api/v1/books/opds/editions/{id}/cover.jpg`: the edition's cover, as the apps' cover.
pub(in crate::api::books) async fn cover(
    State(state): State<Pages>,
    axum::Extension(reader): axum::Extension<Reader>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Response, ApiError> {
    let Some(edition) = edition_seen_with(&state.pool, &reader.access, id).await? else {
        return Err(not_found());
    };
    let Some(name) = edition.cover.clone() else {
        return Err(not_found());
    };
    draw::drawn(
        &state,
        &edition,
        "cover.jpg",
        (COVER_WIDTH, u32::MAX),
        async { Ok(Some(name)) },
    )
    .await
}

/// `GET /api/v1/books/opds/editions/{id}/pages/{number}`: a comic's page (from 0) for OPDS-PSE,
/// as the reader apps get it, at most as wide as asked.
pub(in crate::api::books) async fn stream_page(
    State(state): State<Pages>,
    axum::Extension(reader): axum::Extension<Reader>,
    UrlPath((id, number)): UrlPath<(i64, usize)>,
    Query(asked): Query<Asked>,
) -> Result<Response, ApiError> {
    let Some(edition) = edition_seen_with(&state.pool, &reader.access, id).await? else {
        return Err(not_found());
    };
    let Some((file, name, width, height)) = page(&state.pool, &edition, &page_file(number)).await?
    else {
        return Err(not_found());
    };
    draw::drawn(
        &state,
        &edition,
        &file,
        bounds(&asked, width, height),
        async { Ok(Some(name)) },
    )
    .await
}
