//! Requests: anyone signed in asks for a title, for music or for a book and follows it; admins
//! approve or decline, choose where approved titles go, and whose requests are let through.
//! Lists and streams give book requests only to clients that ask for them by kind.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router, middleware};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_admin, require_user};
use crate::deezer;
use crate::fulfil::{self, Sources};
use crate::musicbrainz;
use crate::playlist_import::{self, ImportSummary, ImportView};
use crate::request_search::{self, Candidate};
use crate::requests::{self, Choice, NewRequest, Refused, RequestView};

mod admin_settings;
mod asking;
mod books;
mod deciding;
mod listing;
mod playlists;

use admin_settings::*;
use asking::*;
use books::*;
use deciding::*;
use listing::*;
pub(crate) use listing::{kinds_asked, newest};
use playlists::*;

#[derive(Clone)]
struct RequestState {
    pool: SqlitePool,
    musicbrainz: Option<Arc<musicbrainz::Client>>,
    /// TMDB, and what fetches an approved request's title.
    sources: Sources,
    /// Wikidata and Commons, for artists' portraits; there only with MusicBrainz on.
    wikimedia: Option<Arc<crate::wikimedia::Client>>,
    /// Deezer, for finding music while its setting is on ([`RequestState::deezer`]).
    deezer: Option<Arc<deezer::Client>>,
}

impl RequestState {
    /// Deezer, while finding music there is on.
    async fn deezer(&self) -> sqlx::Result<Option<&deezer::Client>> {
        let on = crate::settings::deezer_search(&self.pool).await?;
        Ok(self.deezer.as_deref().filter(|_| on))
    }
}

/// Asking for things and following one's own requests, for everyone signed in; approving,
/// declining and the request settings, for admins only. Without Wikidata and Commons: the
/// server's are [`routes_finding`].
#[cfg(test)]
pub fn routes(
    pool: SqlitePool,
    musicbrainz: Option<Arc<musicbrainz::Client>>,
    sources: Sources,
) -> Router {
    routes_with(pool, musicbrainz, sources, None)
}

/// [`routes`], with Wikidata and Commons for artists' portraits in searches.
#[cfg(test)]
pub fn routes_with(
    pool: SqlitePool,
    musicbrainz: Option<Arc<musicbrainz::Client>>,
    sources: Sources,
    wikimedia: Option<Arc<crate::wikimedia::Client>>,
) -> Router {
    routes_finding(pool, musicbrainz, sources, wikimedia, None)
}

/// [`routes`], with Wikidata and Commons for artists' portraits in searches, and Deezer for
/// finding music.
pub fn routes_finding(
    pool: SqlitePool,
    musicbrainz: Option<Arc<musicbrainz::Client>>,
    sources: Sources,
    wikimedia: Option<Arc<crate::wikimedia::Client>>,
    deezer: Option<Arc<deezer::Client>>,
) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    let state = RequestState {
        pool,
        musicbrainz,
        sources,
        wikimedia,
        deezer,
    };
    let users = Router::new()
        .route("/api/v1/requests", get(list).post(create))
        .route("/api/v1/requests/books", post(create_book))
        .route("/api/v1/requests/events", get(events))
        .route("/api/v1/requests/search", get(search))
        .route("/api/v1/requests/search/music", get(search_music))
        .route(
            "/api/v1/requests/imports",
            get(imports)
                .post(import)
                .layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route(
            "/api/v1/requests/imports/{id}",
            get(one_import).delete(remove_import),
        )
        .route("/api/v1/requests/looking-up", get(looking_up))
        .route("/api/v1/requests/looking-up/{id}", delete(stop_looking_up))
        .route(
            "/api/v1/requests/{id}",
            get(one).put(change).delete(withdraw),
        )
        .route_layer(middleware::from_fn_with_state(auth.clone(), require_user));
    let admins = Router::new()
        .route("/api/v1/requests/{id}/approve", post(approve))
        .route("/api/v1/requests/{id}/decline", post(decline))
        .route("/api/v1/requests/{id}/reopen", post(reopen))
        .route(
            "/api/v1/requests/imports/{id}/approve",
            post(approve_import),
        )
        .route("/api/v1/requests/soulseek", get(soulseek))
        .route(
            "/api/v1/requests/soulseek/candidates",
            get(soulseek_candidates).post(soulseek_found),
        )
        .route("/api/v1/requests/settings", get(settings))
        .route(
            "/api/v1/requests/settings/defaults/{kind}",
            put(set_defaults),
        )
        .route("/api/v1/requests/settings/users/{id}", put(set_user))
        .route("/api/v1/requests/settings/books", get(book_settings))
        .route(
            "/api/v1/requests/settings/books/{kind}",
            put(set_book_defaults),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin));
    users.merge(admins).with_state(state)
}

pub(super) fn refused(refused: Refused) -> ApiError {
    let status = match refused {
        Refused::Invalid(_) => StatusCode::BAD_REQUEST,
        Refused::NotFound | Refused::NotYours => StatusCode::NOT_FOUND,
        Refused::Outside(_) => StatusCode::BAD_GATEWAY,
        Refused::NoMetadata
        | Refused::NoMusicBrainz
        | Refused::Already(_)
        | Refused::Decided
        | Refused::NoLibrary(_)
        | Refused::Unavailable(_)
        | Refused::Conflict(_) => StatusCode::CONFLICT,
    };
    // Someone else's request is as good as none, to anyone but an admin.
    let message = match refused {
        Refused::NotYours => Refused::NotFound.to_string(),
        other => other.to_string(),
    };
    ApiError::new(status, message)
}

#[cfg(test)]
mod tests;
