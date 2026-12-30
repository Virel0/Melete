//! Only an explicit POST can authorize cleanup of a fresh watch torrent.
use super::*;
use tokio::{sync::Notify, time::Instant};

mod edges;
mod recovery;
pub(super) use recovery::{Backup, support};

const LIFETIME: Duration = Duration::from_secs(6 * 3600);
const MAX: usize = 4;

struct Ticket {
    stream: Arc<downloads::Stream>,
    until: Instant,
    used: Instant,
    closed: bool,
    hint: Option<(String, Instant)>,
    wake: Arc<Notify>,
    timer: tokio::task::AbortHandle,
}
impl Ticket {
    // The registry and, during a final check, the cleanup task itself are
    // the only permitted references. Every live response holds its own.
    fn ready(&self, references: usize) -> bool {
        self.until > Instant::now()
            && (self.closed || self.used.elapsed() >= Duration::from_secs(30 * 60))
            && Arc::strong_count(&self.stream) == references
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

#[derive(Default)]
pub(super) struct Streams {
    tickets: std::sync::Mutex<HashMap<Session, Ticket>>,
    starts: tokio::sync::Mutex<()>,
}

impl Streams {
    // Health observers are not readers. They must never postpone cleanup.
    pub(super) fn live(&self, key: &Session) -> bool {
        self.tickets
            .lock()
            .expect("stream tickets")
            .get(key)
            .is_some_and(|t| !t.closed && t.until > Instant::now())
    }

    pub(super) fn get(&self, key: &Session) -> Result<Arc<downloads::Stream>, ApiError> {
        self.tickets
            .lock()
            .expect("stream tickets")
            .get_mut(key)
            .filter(|t| !t.closed && t.until > Instant::now())
            .map(|t| {
                t.used = Instant::now();
                t.stream.clone()
            })
            .ok_or_else(missing)
    }

    pub(super) fn released(&self, key: &Session, reader: Arc<downloads::Stream>) {
        let mut tickets = self.tickets.lock().expect("stream tickets");
        if let Some(t) = tickets.get_mut(key) {
            drop(reader);
            t.used = Instant::now();
            if t.closed && t.ready(1) {
                t.wake.notify_one();
            }
        }
    }

    async fn attempt(
        &self,
        key: &Session,
        login: &Lease,
        pool: &SqlitePool,
        p: &Pipeline,
    ) -> Option<()> {
        let target = {
            let tickets = self.tickets.lock().expect("stream tickets");
            tickets.get(key).filter(|t| t.ready(1))?.stream.clone()
        };
        login.check().await.ok()?;
        target
            .cleanup(pool, p, async {
                if login.check().await.is_err() {
                    return false;
                }
                let mut tickets = self.tickets.lock().expect("stream tickets");
                let Some(t) = tickets.get_mut(key) else {
                    return false;
                };
                if !Arc::ptr_eq(&target, &t.stream) || !t.ready(2) {
                    return false;
                }
                // Block new readers before handing the single removal to Deluge.
                t.closed = true;
                true
            })
            .await
    }

    fn remember(
        self: &Arc<Self>,
        key: Session,
        stream: downloads::Stream,
        state: &DownloadState,
        login: Lease,
    ) {
        let until = Instant::now() + LIFETIME;
        let weak = Arc::downgrade(self);
        let expire = key.clone();
        let wake = Arc::new(Notify::new());
        let signal = wake.clone();
        let cleanup = stream.cleanup_enabled();
        let pool = state.pool.clone();
        // Held, not looked up: another service's new settings replace it with one just like it.
        // New download settings drop the streams, which ends this.
        let pipeline = state.pipeline.clone();
        let timer = tokio::spawn(async move {
            if cleanup {
                let worker = async {
                    loop {
                        tokio::select! {
                            _ = signal.notified() => {},
                            _ = tokio::time::sleep(Duration::from_secs(60)) => {},
                        }
                        let Some(streams) = weak.upgrade() else { break };
                        let Some(p) = &pipeline else { break };
                        if streams.attempt(&expire, &login, &pool, p).await.is_some() {
                            break;
                        }
                    }
                };
                let _ = tokio::time::timeout_at(until, worker).await;
            } else {
                tokio::time::sleep_until(until).await;
            }
            if let Some(streams) = weak.upgrade() {
                streams
                    .tickets
                    .lock()
                    .expect("stream tickets")
                    .remove(&expire);
            }
        })
        .abort_handle();
        self.tickets.lock().expect("stream tickets").insert(
            key,
            Ticket {
                stream: Arc::new(stream),
                until,
                used: Instant::now(),
                closed: false,
                hint: None,
                wake,
                timer,
            },
        );
    }
}

fn private(value: serde_json::Value) -> Response {
    (
        [(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        )],
        Json(value),
    )
        .into_response()
}

pub(in crate::api::downloads) async fn start(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    let (p, _permit) = permit(&state, limit)?;
    let login = Lease::new(&state, &current, &request)?;
    let cleanup = match request.uri().query() {
        None | Some("cleanup=false") => false,
        Some("cleanup=true") => true,
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "unexpected stream options",
            ));
        }
    };
    drop(request);
    let streams = &state.watch.streams;
    let busy = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "no free stream slot");
    // Reserve a slot before fetching anything. Never evict a playing stream.
    let _start = streams.starts.try_lock().map_err(|_| busy())?;
    if streams.tickets.lock().expect("stream tickets").len() >= MAX {
        return Err(busy());
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| unavailable())?;
    let key = format!("{:032x}", u128::from_be_bytes(random));
    let _order = crate::episode_order::SWITCHING.read().await;
    let (mut target, bytes) = tokio::time::timeout(
        Duration::from_secs(60),
        downloads::prepare_stream(&state.pool, p, id, cleanup),
    )
    .await
    .map_err(|_| unavailable())?
    .map_err(|_| unavailable())?
    .map_err(|e| match e {
        Refused::NoRelease => missing(),
        Refused::Fetch(_) => unavailable(),
        Refused::NoRoom => {
            ApiError::new(StatusCode::CONFLICT, "the download server is low on room")
        }
        _ => ApiError::new(
            StatusCode::CONFLICT,
            "choose an accepted v1 video release outside existing downloads",
        ),
    })?;
    let edges = p.deluge.prepare_edges(&target).await;
    login.check().await?;
    p.deluge
        .start_stream(&target, &bytes, edges.as_ref())
        .await
        .map_err(|_| unavailable())?;
    drop(bytes);
    if cleanup {
        target.enable_cleanup(p).await;
    }
    login.check().await?;
    let enabled = target.cleanup_enabled();
    let observer = edges.map(|plan| (plan, login.unbound()));
    streams.remember(login.key(&key), target, &state, login);
    if let Some((plan, lease)) = observer {
        edges::follow(&state, lease, key.clone(), plan);
    }
    Ok(private(json!({"id":key,"cleanup":enabled})))
}

pub(in crate::api::downloads) async fn list(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    uncapped(limit)?;
    let login = Lease::new(&state, &current, &request)?;
    let enabled = state
        .pipeline
        .as_ref()
        .is_some_and(|p| p.deluge.previews && p.seedbox.is_some());
    let search = request
        .uri()
        .query()
        .and_then(|q| q.strip_prefix("candidates="))
        .and_then(|n| n.parse::<i64>().ok())
        .filter(|n| *n > 0);
    drop(request);
    let streams = &state.watch.streams;
    let mut suggestions = HashMap::new();
    if enabled && let Some(search) = search {
        // Snapshot only this login. Listing hints must not reset an idle
        // timer or hold the ticket lock while waiting on the database.
        let snapshot: Vec<_> = streams
            .tickets
            .lock()
            .expect("stream tickets")
            .iter()
            .filter(|((owner, _), t)| login.owns(owner) && !t.closed && t.until > Instant::now())
            .map(|((_, key), t)| (key.clone(), t.stream.clone()))
            .collect();
        let mut open: HashSet<_> = snapshot.iter().map(|(_, s)| s.hash.clone()).collect();
        let _ = tokio::time::timeout(Duration::from_millis(500), async {
            for (key, stream) in snapshot {
                if let Ok(ids) = stream.candidates(&state.pool, search, &mut open).await {
                    suggestions.insert(key, ids);
                }
            }
        })
        .await;
        login.check().await?;
    }
    let tickets = streams.tickets.lock().expect("stream tickets");
    let mut candidates = Vec::new();
    let items: Vec<_> = tickets
        .iter()
        .filter(|((owner, _), t)| {
            enabled && !t.closed && login.owns(owner) && t.until > Instant::now()
        })
        .map(|((_, key), t)| {
            if let Some(ids) = suggestions.remove(key) {
                candidates.extend(ids);
            }
            json!({"id":key,"title":t.stream.title,"cleanup":t.stream.cleanup_enabled()})
        })
        .collect();
    let mut result = json!({"enabled":enabled,"cleanup":enabled,"items":items});
    if search.is_some() {
        result["candidates"] = json!(candidates);
    }
    Ok(private(result))
}

pub(in crate::api::downloads) async fn close(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    uncapped(limit)?;
    let login = Lease::new(&state, &current, &request)?;
    let key = login.key(&id);
    let mut tickets = state.watch.streams.tickets.lock().expect("stream tickets");
    let t = tickets
        .get_mut(&key)
        .filter(|t| !t.closed && t.until > Instant::now())
        .ok_or_else(missing)?;
    if t.stream.cleanup_enabled() {
        t.closed = true;
        t.wake.notify_one();
    } else {
        tickets.remove(&key);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn lookup(
    state: &DownloadState,
    p: &Pipeline,
    login: &mut Lease,
    key: &str,
) -> Result<(String, Vec<Video>), ApiError> {
    let view = view(state, p, login, key, Inspect::Files).await?;
    Ok((view.hash, view.files))
}

/// Validate a selected file and request advice only for a recent failed read.
pub(super) async fn playback(
    state: &DownloadState,
    p: &Pipeline,
    login: &mut Lease,
    key: &str,
    probe: Option<std::ops::Range<usize>>,
) -> Result<(String, Vec<Video>, bool), ApiError> {
    let inspect = probe.map_or(Inspect::Files, Inspect::Gap);
    let view = view(state, p, login, key, inspect).await?;
    Ok((view.hash, view.files, view.pending))
}

enum Inspect {
    Files,
    Recovery,
    Gap(std::ops::Range<usize>),
}

struct View {
    pending: bool,
    hash: String,
    files: Vec<Video>,
    gaps: Option<crate::media_source::verified::Gaps>,
}

async fn view(
    state: &DownloadState,
    p: &Pipeline,
    login: &mut Lease,
    key: &str,
    inspect: Inspect,
) -> Result<View, ApiError> {
    let target = state.watch.streams.get(&login.key(key))?;
    login.bind(key, target.clone());
    let managed: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM downloads WHERE infohash=?)")
            .bind(&target.hash)
            .fetch_one(&state.pool)
            .await?;
    if managed
        || crate::blocklist::blocks(&state.pool, &target.title, Some(&target.hash))
            .await
            .map_err(|_| unavailable())?
    {
        return Err(missing());
    }
    // Normal playback and file listings never need a map.
    let count = (!matches!(inspect, Inspect::Files))
        .then(|| target.manifest.public_piece_count())
        .flatten();
    let at = Instant::now();
    let status = watch_status(p, &target.hash, count.is_some()).await?;
    let (pending, gaps) = match inspect {
        Inspect::Files => (false, None),
        Inspect::Gap(window) => (count.is_some_and(|n| status.pending(n, window)), None),
        Inspect::Recovery => (
            false,
            count
                .and_then(|n| status.gaps(n))
                .map(|missing| crate::media_source::verified::Gaps { at, missing }),
        ),
    };
    Ok(View {
        pending,
        gaps,
        hash: target.hash.clone(),
        files: videos(
            p,
            status,
            Some(target.manifest.clone()),
            Some(&target.folder),
        )?,
    })
}

pub(in crate::api::downloads) async fn files(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    let (p, _permit) = permit(&state, limit)?;
    let mut login = Lease::new(&state, &current, &request)?;
    drop(request);
    let (hash, files) = lookup(&state, p, &mut login, &id).await?;
    login.check().await?;
    selectors(&state, &login, Origin::Stream(id), hash, files)
}
