//! `GET /api/v1/admin/local-ai` (admins only): whether this build runs Melete's own models,
//! whether the local AI is on, each model with every file's state in the models folder, how
//! far the library's titles are embedded, and how downloads of the models' files stand.
//! `POST /api/v1/admin/local-ai/models/{id}/download` and `POST /api/v1/admin/local-ai/download`
//! start downloading one model's files, or those the features turned on need, from Helicon's
//! release, with downloading turned on. The first also says which engine answers each AI
//! feature now, the local AI or OpenRouter, and what leaves the server for it.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde::Serialize;
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, require_admin};
use crate::local_ai::catalogue::{File, HELICON_VERSION, MODELS, Model};
use crate::local_ai::download::{self, queue};
use crate::local_ai::files::{self, State as FileState};
use crate::local_ai::timings::{self, Timing};
use crate::local_ai::vectors::{self, Progress};

/// The local AI's admin routes, reading the models from `folder`, with downloads of their own.
#[cfg(test)]
pub fn routes(pool: SqlitePool, folder: PathBuf) -> Router {
    routes_with(pool, folder, Arc::default())
}

/// The local AI's admin routes, reading the models from `folder` and downloading into it with
/// `downloads`, which outlasts the API being set up afresh.
pub fn routes_with(pool: SqlitePool, folder: PathBuf, downloads: Arc<queue::Downloads>) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/local-ai", get(local_ai))
        .route("/api/v1/admin/local-ai/download", post(download_needed))
        .route(
            "/api/v1/admin/local-ai/models/{id}/download",
            post(download_model),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(LocalAiState {
            pool,
            folder: Arc::new(folder),
            downloads,
        })
}

#[derive(Clone)]
struct LocalAiState {
    pool: SqlitePool,
    folder: Arc<PathBuf>,
    downloads: Arc<queue::Downloads>,
}

#[derive(Serialize)]
struct LocalAi {
    /// Each AI feature, the engine it uses now and what leaves the server for it: OpenRouter as
    /// the settings set it up, the local AI with the models in the folder.
    features: Vec<crate::ai_engines::Feature>,
    built: bool,
    on: bool,
    threads: usize,
    models: Vec<ModelView>,
    titles: Progress,
    download: DownloadView,
}

/// Downloading the models' files from Helicon's release.
#[derive(Serialize)]
struct DownloadView {
    /// Whether an admin turned downloading on.
    on: bool,
    /// The Helicon release they come from.
    release: &'static str,
    /// The models the features turned on need, by id.
    needed: Vec<&'static str>,
    #[serde(flatten)]
    status: queue::Status,
}

/// What starting a download did.
#[derive(Serialize)]
struct Started {
    /// How many files were added to the queue.
    added: usize,
    download: queue::Status,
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
    let openrouter = crate::settings::load(&state.pool)
        .await?
        .openrouter
        .is_some();
    let facts = crate::ai_engines::facts(&state.pool, &state.folder, openrouter).await?;
    Ok(Json(LocalAi {
        features: crate::ai_engines::features(&facts),
        built: crate::local_ai::BUILT,
        on: crate::local_ai::on(&state.pool).await?,
        threads: crate::local_ai::threads(&state.pool).await?,
        models,
        titles: vectors::progress(&state.pool).await?,
        download: DownloadView {
            on: download::on(&state.pool).await?,
            release: HELICON_VERSION,
            needed: queue::needed(&state.pool)
                .await?
                .iter()
                .map(|m| m.id)
                .collect(),
            status: state.downloads.status(),
        },
    }))
}

/// Downloads one model's files.
async fn download_model(
    State(state): State<LocalAiState>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Started>), ApiError> {
    // Only the catalogue's models, so only the catalogue's file names, are ever asked for.
    let Some(model) = MODELS.iter().find(|m| m.id == id) else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "No such model"));
    };
    may_download(&state.pool).await?;
    Ok(start(&state, &[*model]))
}

/// Downloads the files the features turned on need.
async fn download_needed(
    State(state): State<LocalAiState>,
) -> Result<(StatusCode, Json<Started>), ApiError> {
    may_download(&state.pool).await?;
    let models = queue::needed(&state.pool).await?;
    if models.is_empty() {
        return Err(ApiError::reasoned(
            StatusCode::CONFLICT,
            "nothing_needed",
            "The local AI is off, so no feature needs its models.",
        ));
    }
    Ok(start(&state, &models))
}

/// Refuses unless downloading is on, in a build that runs models.
async fn may_download(pool: &SqlitePool) -> Result<(), ApiError> {
    if !download::on(pool).await? {
        return Err(ApiError::reasoned(
            StatusCode::CONFLICT,
            "download_off",
            "Downloading models is off: turn on \"Download models from Helicon's releases\" in the local AI's settings, or place the files in models/ by hand.",
        ));
    }
    if !crate::local_ai::BUILT {
        return Err(ApiError::reasoned(
            StatusCode::CONFLICT,
            "not_built",
            "This build has no local AI, so it can't run models: use the image tagged -ai to download and run them.",
        ));
    }
    Ok(())
}

fn start(state: &LocalAiState, models: &[Model]) -> (StatusCode, Json<Started>) {
    let files = queue::files_of(models);
    let added = state
        .downloads
        .start(state.pool.clone(), (*state.folder).clone(), &files);
    let download = state.downloads.status();
    (StatusCode::ACCEPTED, Json(Started { added, download }))
}

#[cfg(test)]
mod tests;
