//! Search memory's side of finding by description (`crate::search_memory`): keeping a search
//! and moving up what the same person chose after the same search before, the app saying which
//! result was opened, and each person clearing their own.

use axum::extract::Path;

use super::*;
use crate::db::unix_now;
use crate::search_memory::{self, Kind as MemoryKind};

fn memory_kind(kind: TitleKind) -> MemoryKind {
    match kind {
        TitleKind::Movie => MemoryKind::Movie,
        TitleKind::Series => MemoryKind::Series,
    }
}

/// With search memory on, moves up in `results` what this person opened and watched after the
/// same search, and keeps this search with its results as shown; its id. None with search
/// memory off or nothing found.
pub(super) async fn remember(
    pool: &SqlitePool,
    current: &CurrentUser,
    kind: TitleKind,
    query: &str,
    results: &mut Vec<Value>,
) -> Result<Option<i64>, ApiError> {
    if !search_memory::on(pool).await? {
        return Ok(None);
    }
    let now = unix_now();
    let kind = memory_kind(kind);
    let ids: Vec<i64> = results.iter().filter_map(|r| r["id"].as_i64()).collect();
    let lifts = search_memory::lifts(pool, current.user.id, kind, query, now).await?;
    if !lifts.is_empty() {
        let mut taken: Vec<Option<Value>> = results.drain(..).map(Some).collect();
        for i in search_memory::reorder(&ids, &lifts) {
            if let Some(result) = taken.get_mut(i).and_then(Option::take) {
                results.push(result);
            }
        }
    }
    let shown: Vec<i64> = results.iter().filter_map(|r| r["id"].as_i64()).collect();
    Ok(search_memory::remember(pool, current.user.id, kind, query, &shown, now).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Opened {
    /// The movie's or series' id, as the search's results gave it.
    id: i64,
}

/// The app opened one of a search's results. Nothing is kept with search memory off.
pub(super) async fn opened(
    State(state): State<AiState>,
    Extension(current): Extension<CurrentUser>,
    Path(search): Path<i64>,
    Json(body): Json<Opened>,
) -> Result<StatusCode, ApiError> {
    if !search_memory::on(&state.pool).await? {
        return Ok(StatusCode::NO_CONTENT);
    }
    if search_memory::opened(&state.pool, current.user.id, search, body.id, unix_now()).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no such search of yours with that result, or it was forgotten",
        ))
    }
}

/// Forgets what the signed-in person searched by description and chose from it.
pub(super) async fn forget(
    State(state): State<AiState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<StatusCode, ApiError> {
    search_memory::forget(&state.pool, current.user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
