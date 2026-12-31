//! Preview one existing video download. A random selector is useful only to the login
//! that asked for it. Resolve locations afresh without ever taking a path from the player.
use super::*;
use crate::api::auth::{CurrentUser, credential};
use crate::deluge::streaming::WatchStatus;
use crate::media_source::verified::{Manifest, Mapping};
use crate::ways_in::VideoLimit;
use axum::{
    Extension,
    extract::Request,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path as FilePath,
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
mod access;
mod activity;
use activity::Activity;
#[cfg(feature = "pieria")]
mod conversion;
mod diagnostics;
use diagnostics::Stage;
mod gap;
mod health;
pub(super) use health::events;
mod ranges;
#[cfg(test)]
mod tests;
pub(super) mod watch_only;
use access::Lease;

const MAX_CHOICES: usize = 512;

#[derive(Clone)]
enum Origin {
    Download { id: i64, added: i64 },
    Stream(String),
}

#[derive(Clone)]
struct Selection {
    gap: gap::Gap,
    backup: watch_only::Backup,
    origin: Origin,
    hash: String,
    index: usize,
    fingerprint: [u8; 32],
    verified: bool,
    activity: Activity,
    health: tokio::sync::watch::Sender<bool>,
}
type Session = (Vec<u8>, String);

/// Outlasts the router being set up afresh for another service ([`super::Watch`]). Replacing
/// the download settings drops all selectors.
pub(super) struct Shelf {
    streams: Arc<watch_only::Streams>,
    entries: std::sync::Mutex<HashMap<Session, Selection>>,
    requests: Arc<Semaphore>,
    observers: Arc<Semaphore>,
}
impl Default for Shelf {
    fn default() -> Self {
        Self {
            streams: Default::default(),
            entries: Default::default(),
            requests: Arc::new(Semaphore::new(4)),
            observers: Arc::new(Semaphore::new(4)),
        }
    }
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "the playback source is unavailable",
    )
}

fn missing() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such preview")
}

fn uncapped(limit: Option<Extension<VideoLimit>>) -> Result<(), ApiError> {
    if matches!(limit, Some(Extension(VideoLimit(Some(_))))) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "preview requires an uncapped connection",
        ));
    }
    Ok(())
}
fn permit(
    state: &DownloadState,
    limit: Option<Extension<VideoLimit>>,
) -> Result<(&Pipeline, OwnedSemaphorePermit), ApiError> {
    uncapped(limit)?;
    let p = state
        .pipeline
        .as_deref()
        .filter(|p| p.deluge.previews && p.seedbox.is_some())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::CONFLICT,
                "download previews are off or unavailable",
            )
        })?;
    let ticket = state
        .watch
        .requests
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "too many previews in use"))?;
    Ok((p, ticket))
}

struct Video {
    complete: bool,
    mapping: Option<Arc<Mapping>>,
    title: String,
    mime: &'static str,
    schedulable: bool,
    mapped: String,
    /// How much of `mapped` is the folder Deluge saves the download in.
    folder: usize,
    size: u64,
    index: usize,
    fingerprint: [u8; 32],
}

fn valid(path: &str) -> bool {
    path.len() <= 4096
        && !crate::deluge::streaming::reserved(path)
        && !path.chars().any(char::is_control)
        && !path.contains('\\')
        && crate::paths::plain(path)
}

fn map_files(
    manifest: Arc<Manifest>,
    root: &str,
    status: &WatchStatus,
) -> Result<Arc<Mapping>, ApiError> {
    if status.files.len() != manifest.count() {
        return Err(missing());
    }
    let mut paths = vec![None; manifest.count()];
    for file in &status.files {
        let i = file.index;
        if !valid(&file.path) || !manifest.matches(i, &file.path, file.size) {
            return Err(missing());
        }
        if manifest.selectable(i) && (status.active(i) || status.complete(i)) {
            paths[i] = Some(file.path.clone());
        }
    }
    Ok(Arc::new(Mapping {
        awaiting: (0..paths.len())
            .map(|i| status.awaiting_first_piece(i))
            .collect(),
        manifest,
        root: root.to_owned(),
        paths,
    }))
}

fn videos(
    p: &Pipeline,
    status: WatchStatus,
    manifest: Option<Arc<Manifest>>,
    watch_folder: Option<&str>,
) -> Result<Vec<Video>, ApiError> {
    let seed = p.seedbox.as_ref().ok_or_else(unavailable)?;
    let saved = status.save_path.trim_end_matches('/');
    let root = seed.sftp_path(saved).ok_or_else(missing)?;
    let root = root.trim_end_matches('/');
    // Only a live session can name its own reserved root. The mapping
    // was checked before submission and belongs to this router.
    let allowed = match watch_folder {
        Some(folder) => saved == folder && manifest.is_some(),
        None => {
            saved.strip_prefix('/').is_some_and(valid)
                && (root.is_empty() || root.strip_prefix('/').is_some_and(valid))
        }
    };
    if !allowed || status.files.len() > 32768 {
        return Err(missing());
    }
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    let mapping = manifest.map(|m| map_files(m, root, &status)).transpose()?;
    let mut choices = Vec::new();
    for file in &status.files {
        if !seen.insert(file.index) || !names.insert(&file.path) || file.index >= status.files.len()
        {
            return Err(missing());
        }
        if let Some(set) = &mapping {
            if set.paths[file.index].is_none() {
                continue;
            }
        } else if !status.complete(file.index) {
            continue;
        }
        if file.size == 0 || !valid(&file.path) || choices.len() >= 128 {
            continue;
        }
        let path = FilePath::new(&file.path);
        let Some(title) = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() <= 512)
        else {
            continue;
        };
        let mime = match path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mkv" => "video/x-matroska",
            _ => continue,
        };
        choices.push(Video {
            complete: status.complete(file.index),
            mapping: mapping.clone(),
            title: title.to_owned(),
            mime,
            schedulable: watch_folder.is_some() && status.schedulable(file.index),
            mapped: format!("{root}/{}", file.path),
            folder: root.len(),
            size: file.size,
            index: file.index,
            // Checked pieces protect a verified file wherever it is, so Deluge may move the
            // finished torrent. Without them its folder is part of what was chosen.
            fingerprint: Sha256::digest(format!(
                "{}\0{}\0{}",
                if mapping.is_some() { "" } else { saved },
                file.path,
                file.size
            ))
            .into(),
        });
    }
    choices.sort_by_key(|v| v.index);
    Ok(choices)
}

async fn lookup(
    pool: &SqlitePool,
    p: &Pipeline,
    id: i64,
    pinned: Option<bool>,
) -> Result<(String, i64, Vec<Video>), ApiError> {
    let (hash,added,state):(String,i64,String)=sqlx::query_as(
        "SELECT infohash, added_at, state FROM downloads WHERE id=? AND source='torrent' AND retired_at IS NULL
         AND (wanted_movie_id IS NOT NULL OR wanted_series_id IS NOT NULL)
         AND state IN ('completed','transferring','downloading')")
        .bind(id).fetch_optional(pool).await?.ok_or_else(missing)?;
    // An active selection stays verified even if Deluge finishes between seeks.
    // Never reuse a completed selection for a row that has gone back to downloading.
    let active = state == "downloading";
    if active && pinned == Some(false) {
        return Err(missing());
    }
    let manifest = if pinned.unwrap_or(active) {
        Some(p.deluge.recent.get(id, &hash).ok_or_else(missing)?)
    } else {
        None
    };
    let status = watch_status(p, &hash, false).await?;
    Ok((hash, added, videos(p, status, manifest, None)?))
}
async fn watch_status(p: &Pipeline, hash: &str, pieces: bool) -> Result<WatchStatus, ApiError> {
    tokio::time::timeout(Duration::from_secs(15), p.deluge.watch_files(hash, pieces))
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?
        .ok_or_else(missing)
}

/// Return just the base filename, type and a fresh selector. No SFTP read on listing.
pub(super) async fn prepare(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    let (p, _permit) = permit(&state, limit)?;
    let login = Lease::new(&state, &current, &request)?;
    drop(request);
    let (hash, added, files) = lookup(&state.pool, p, id, None).await?;
    if files.is_empty() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no video available"));
    }
    login.check().await?;
    selectors(&state, &login, Origin::Download { id, added }, hash, files)
}

fn selectors(
    state: &DownloadState,
    login: &Lease,
    origin: Origin,
    hash: String,
    files: Vec<Video>,
) -> Result<Response, ApiError> {
    let mut entries = state.watch.entries.lock().expect("preview choices");
    entries.retain(|_, s| s.activity.live());
    let mut rows = Vec::new();
    for f in files {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| unavailable())?;
        let key = format!("grab.{:032x}", u128::from_be_bytes(random));
        if entries.len() >= MAX_CHOICES
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, s)| s.activity.latest())
                .map(|(k, _)| k.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(
            login.key(&key),
            Selection {
                gap: Default::default(),
                backup: Default::default(),
                origin: origin.clone(),
                hash: hash.clone(),
                index: f.index,
                fingerprint: f.fingerprint,
                verified: f.mapping.is_some(),
                activity: Activity::new(),
                health: tokio::sync::watch::Sender::new(false),
            },
        );
        rows.push(json!({"id":key,"title":f.title,"mime":f.mime}));
    }
    #[cfg(feature = "pieria")]
    let hls = conversion::helper().is_some();
    #[cfg(not(feature = "pieria"))]
    let hls = false;
    let choices = json!({"items":rows,"hls":hls});
    #[cfg(feature = "pieria")]
    let choices = conversion::offer(choices, hls);
    Ok((
        [(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        )],
        Json(choices),
    )
        .into_response())
}

async fn selected_video(
    state: &DownloadState,
    p: &Pipeline,
    login: &mut Lease,
    selection: &Selection,
    probe: Option<std::ops::Range<usize>>,
) -> Result<(Video, bool), ApiError> {
    let (hash, files, waiting) = match &selection.origin {
        Origin::Download { id, added } => {
            let (hash, when, files) = lookup(&state.pool, p, *id, Some(selection.verified)).await?;
            if *added != when {
                return Err(missing());
            }
            (hash, files, false)
        }
        Origin::Stream(key) => watch_only::playback(state, p, login, key, probe).await?,
    };
    if hash != selection.hash {
        return Err(missing());
    }
    let video = files
        .into_iter()
        .find(|f| f.index == selection.index && f.fingerprint == selection.fingerprint)
        .ok_or_else(missing)?;
    Ok((video, waiting))
}

/// Recheck the selected row and current torrent before opening a read-only SFTP handle.
pub(super) async fn play(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    let (p, permit) = permit(&state, limit)?;
    let mut login = Lease::new(&state, &current, &request)?;
    let mut selection = {
        let mut entries = state.watch.entries.lock().expect("preview choices");
        entries.retain(|_, s| s.activity.live());
        let s = entries.get(&login.key(&id)).ok_or_else(missing)?;
        s.activity.touch();
        s.clone()
    };
    let seed = p.seedbox.as_ref().ok_or_else(unavailable)?;
    #[cfg(feature = "pieria")]
    let conversion = conversion::Request::parse(&request, &selection)?;
    let (method, headers) = (request.method(), request.headers());
    let direct = request.uri().query().is_none();
    let reading = direct && method == axum::http::Method::GET;
    if reading {
        selection.gap.begin();
    }
    let failed = |stage| {
        if direct {
            diagnostics::record(stage);
        }
        unavailable()
    };
    let probe = selection.gap.probe(&request);
    // Only a live choice from this login can start key exchange. Recheck
    // Deluge concurrently. Do not send credentials until both checks pass.
    let open = async {
        let validate = async {
            selected_video(&state, p, &mut login, &selection, probe)
                .await
                .inspect_err(|e| diagnostics::lookup(e, direct))
        };
        let exchange = async { Ok::<_, ApiError>(seed.handshake().await) };
        let ((video, waiting), pending) = tokio::try_join!(biased; validate, exchange)?;
        login.check().await?;
        if waiting && video.schedulable && selection.gap.current() {
            return Ok(None);
        }
        let pending = pending.map_err(|_| failed(Stage::Handshake))?;
        let preview = video.mapping.is_none() && ranges::early_prefix(method, headers, video.size);
        let watch = ranges::long_watch(reading, &selection.origin, headers, video.size);
        let connection = if preview {
            #[cfg(feature = "pieria")]
            let grouped = conversion
                .as_ref()
                .is_some_and(conversion::Request::grouped_cut);
            #[cfg(not(feature = "pieria"))]
            let grouped = false;
            pending.preview(grouped).await
        } else if watch {
            pending.watch().await
        } else {
            pending.stream().await
        };
        let connection = Arc::new(connection.map_err(|_| failed(Stage::Session))?);
        login.check().await?;
        let mime = video.mime;
        let file = crate::media_source::remote(
            connection.clone(),
            &video.mapped,
            video.folder,
            video.size,
            video.mapping.map(|m| (m, video.index)),
            watch_only::support(
                &state,
                &login,
                selection.clone(),
                connection.clone(),
                video.schedulable && reading,
            ),
        )
        .await
        .map_err(|_| failed(Stage::Open))?;
        Ok::<_, ApiError>(Some((file, mime, (preview || watch).then_some(connection))))
    };
    let Some((file, mime, queued)) = tokio::time::timeout(Duration::from_secs(30), open)
        .await
        .map_err(|_| failed(Stage::OpenTimeout))??
    else {
        return Ok(ranges::waiting());
    };
    #[cfg(feature = "pieria")]
    if let Some(conversion) = conversion {
        login.check().await?;
        let response = conversion.serve(file, &login).await?;
        login.check().await?;
        return Ok(selection.activity.track(login.guard(response)));
    }
    let response = ranges::serve(request, file, mime, permit).await;
    login.check().await?;
    // Queued SFTP reads age behind earlier replies. Allow a longer wait
    // only after a successful prefix. HTTP limits and lease checks still apply.
    if let Some(connection) = queued
        && response.status().is_success()
    {
        connection.sftp.set_timeout(20);
    }
    Ok(selection.activity.track(login.guard(response)))
}
