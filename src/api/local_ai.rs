//! `GET /api/v1/admin/local-ai` (admins only): whether this build runs Melete's own models,
//! whether the local AI is on, each model with every file's state in the models folder, and
//! how far the library's titles are embedded.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::Serialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::local_ai::catalogue::{File, MODELS, Model};
use crate::local_ai::files::{self, State as FileState};
use crate::local_ai::timings::{self, Timing};
use crate::local_ai::vectors::{self, Progress};

/// The local AI's admin route, reading the models from `folder`.
pub fn routes(pool: SqlitePool, folder: PathBuf) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/local-ai", get(local_ai))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(LocalAiState {
            pool,
            folder: Arc::new(folder),
        })
}

#[derive(Clone)]
struct LocalAiState {
    pool: SqlitePool,
    folder: Arc<PathBuf>,
}

#[derive(Serialize)]
struct LocalAi {
    built: bool,
    on: bool,
    threads: usize,
    models: Vec<ModelView>,
    titles: Progress,
}

#[derive(Serialize)]
struct ModelView {
    #[serde(flatten)]
    model: Model,
    state: FileState,
    files: Vec<FileView>,
    timings: Vec<Timing>,
}

#[derive(Serialize)]
struct FileView {
    #[serde(flatten)]
    file: File,
    state: FileState,
}

async fn local_ai(State(state): State<LocalAiState>) -> Result<Json<LocalAi>, ApiError> {
    let folder = state.folder.clone();
    // A file not checked since it changed is read whole, which takes a moment for a large one.
    let models = tokio::task::spawn_blocking(move || {
        MODELS
            .iter()
            .map(|model| {
                let checked = files::check(&folder, model);
                ModelView {
                    model: *model,
                    state: files::model_state(&checked),
                    files: checked
                        .into_iter()
                        .map(|(file, state)| FileView { file, state })
                        .collect(),
                    timings: Vec::new(),
                }
            })
            .collect()
    })
    .await?;
    let mut models: Vec<ModelView> = models;
    for view in &mut models {
        view.timings = timings::of(&state.pool, view.model.id).await?;
    }
    Ok(Json(LocalAi {
        built: crate::local_ai::BUILT,
        on: crate::local_ai::on(&state.pool).await?,
        threads: crate::local_ai::threads(&state.pool).await?,
        models,
        titles: vectors::progress(&state.pool).await?,
    }))
}

#[cfg(test)]
mod tests;
