//! Models for the apps to keep on a device (`crate::local_ai::on_device`), for anyone signed in,
//! while an admin lets devices keep them. `GET /api/v1/ai/device` lists what a device may keep,
//! each file with its size and SHA-256; `GET /api/v1/ai/device/files/{name}` serves one of those
//! files from the models folder, only while it's the catalogue's, with byte ranges so a download
//! resumes and its SHA-256 as its ETag. Off, both answer 403: the routes exist and the server
//! refuses them by an admin's choice, which an app tells from a server too old to have them
//! (404). A name that isn't one of the files offered now, or a file that isn't the catalogue's,
//! is a 404, never a path. Each person may download two files at once.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::body::Body;
use axum::extract::{Path as UrlPath, Request};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use super::*;
use crate::local_ai::catalogue::HELICON_VERSION;
use crate::local_ai::files::{State as FileState, check_file};
use crate::local_ai::on_device::{self, KEEP_DAYS, Offered};

/// How many files each person may download at once.
const AT_ONCE: usize = 2;

/// The downloads under way, by person.
pub(super) type Downloads = Mutex<HashMap<i64, usize>>;

/// One download under way, counted until it's dropped with the answer's body.
struct Downloading(Arc<Downloads>, i64);

impl Downloading {
    /// A download for `user`, unless they have [`AT_ONCE`] under way.
    fn start(downloads: &Arc<Downloads>, user: i64) -> Option<Self> {
        let mut under_way = downloads.lock().expect("no holder panics");
        let count = under_way.entry(user).or_default();
        if *count >= AT_ONCE {
            return None;
        }
        *count += 1;
        Some(Downloading(downloads.clone(), user))
    }
}

impl Drop for Downloading {
    fn drop(&mut self) {
        let mut under_way = self.0.lock().expect("no holder panics");
        if let Some(count) = under_way.get_mut(&self.1) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                under_way.remove(&self.1);
            }
        }
    }
}

/// The refusal while devices may not keep the models.
fn off() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "devices can't keep AI models here; an admin can let them under Local AI",
    )
}

/// The features offered now, or the refusal while it's off.
async fn offered(state: &AiState) -> Result<Vec<Offered>, ApiError> {
    if !on_device::on(&state.pool).await? {
        return Err(off());
    }
    let local = (state.local.as_ref(), state.mixer.as_ref());
    Ok(on_device::offered(&state.pool, local, &state.models).await?)
}

/// What a device may keep now: the features it may answer, with the models each needs, and
/// each model's files with their sizes and SHA-256.
pub(super) async fn about(
    State(state): State<AiState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Value>, ApiError> {
    let offered = offered(&state).await?;
    let features: Vec<Value> = offered
        .iter()
        .map(|o| {
            let models: Vec<&str> = o.models.iter().map(|m| m.id).collect();
            json!({ "feature": o.feature, "models": models, "packs": [] })
        })
        .collect();
    let models: Vec<Value> = on_device::models(&offered)
        .iter()
        .map(|model| {
            let files: Vec<Value> = model
                .files
                .iter()
                .map(|f| {
                    json!({ "name": f.name, "bytes": f.bytes, "sha256": f.sha256,
                            "url": format!("/api/v1/ai/device/files/{}", f.name) })
                })
                .collect();
            json!({ "id": model.id, "licence": model.licence,
                    "attribution": model.attribution, "files": files })
        })
        .collect();
    Ok(Json(json!({
        "on": true,
        "version": on_device::version(true, &offered, &current.access.key()),
        "helicon": HELICON_VERSION,
        "features": features,
        "models": models,
        "packs": [],
        "keep_days": KEEP_DAYS,
    })))
}

/// One of the files offered now, as the catalogue lists it, with ranges.
pub(super) async fn file(
    State(state): State<AiState>,
    Extension(current): Extension<CurrentUser>,
    UrlPath(name): UrlPath<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let offered = offered(&state).await?;
    let no_such = || ApiError::new(StatusCode::NOT_FOUND, "no such model file here");
    let wanted = on_device::file(&offered, &name).ok_or_else(no_such)?;
    let folder = state.models.as_ref().clone();
    let checked = tokio::task::spawn_blocking(move || check_file(&folder, &wanted))
        .await
        .unwrap_or(FileState::Unreadable);
    if checked != FileState::Ready {
        tracing::warn!(file = wanted.name, state = ?checked, "a model file a device asked for isn't the catalogue's");
        return Err(no_such());
    }
    let Some(downloading) = Downloading::start(&state.downloads, current.user.id) else {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!("that's {AT_ONCE} downloads at once; wait for one to finish"),
        ));
    };
    let etag = format!("\"{}\"", wanted.sha256);
    let request = without_stale_range(request, &etag);
    let response = ServeFile::new(state.models.join(wanted.name))
        .oneshot(request)
        .await
        .map_err(|err| anyhow::anyhow!("serving {}: {err}", wanted.name))?;
    let (mut parts, body) = response.into_parts();
    let body = futures_util::StreamExt::map(Body::new(body).into_data_stream(), move |chunk| {
        let _held = &downloading;
        chunk
    });
    if let Ok(value) = HeaderValue::from_str(&etag) {
        parts.headers.insert(header::ETAG, value);
    }
    parts.headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-transform"),
    );
    parts.headers.remove(header::LAST_MODIFIED);
    Ok(Response::from_parts(parts, Body::from_stream(body)))
}

/// `request` without its Range when an If-Range names anything but `etag`, so a download that
/// can't resume gets the whole file.
fn without_stale_range(mut request: Request, etag: &str) -> Request {
    let headers = request.headers_mut();
    let stale = headers
        .get(header::IF_RANGE)
        .is_some_and(|v| v.as_bytes() != etag.as_bytes());
    if stale {
        headers.remove(header::RANGE);
    }
    headers.remove(header::IF_RANGE);
    // The ETag stands for the file; the time it was written doesn't.
    headers.remove(header::IF_MODIFIED_SINCE);
    headers.remove(header::IF_UNMODIFIED_SINCE);
    request
}

#[cfg(test)]
mod tests;
