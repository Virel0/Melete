//! One explicit POST can start one torrent. Listing, playback and closing
//! only consult a session-bound ticket and never submit or remove a torrent.
use super::*;
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(6 * 3600);
const MAX: usize = 4;

struct Ticket {
    stream: Arc<downloads::Stream>,
    until: Instant,
    timer: tokio::task::AbortHandle,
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
    pub(super) fn get(&self, key: &Session) -> Result<Arc<downloads::Stream>, ApiError> {
        self.tickets
            .lock()
            .expect("stream tickets")
            .get(key)
            .filter(|t| t.until > Instant::now())
            .map(|t| t.stream.clone())
            .ok_or_else(missing)
    }

    fn remember(self: &Arc<Self>, key: Session, stream: downloads::Stream) {
        let until = Instant::now() + LIFETIME;
        let weak = Arc::downgrade(self);
        let expire = key.clone();
        let timer = tokio::spawn(async move {
            tokio::time::sleep_until(until).await;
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
    if request.uri().query().is_some() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "unexpected stream options",
        ));
    }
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
    let (target, bytes) = tokio::time::timeout(
        Duration::from_secs(60),
        downloads::prepare_stream(&state.pool, p, id),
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
    login.check().await?;
    p.deluge
        .start_stream(&target, &bytes)
        .await
        .map_err(|_| unavailable())?;
    login.check().await?;
    streams.remember(login.key(&key), target);
    Ok(private(json!({"id":key,"cleanup":false})))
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
    let tickets = state.watch.streams.tickets.lock().expect("stream tickets");
    let items: Vec<_> = tickets
        .iter()
        .filter(|((owner, _), t)| enabled && login.owns(owner) && t.until > Instant::now())
        .map(|((_, key), t)| json!({"id":key,"title":t.stream.title,"cleanup":false}))
        .collect();
    Ok(private(json!({"enabled":enabled,"items":items})))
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
    state
        .watch
        .streams
        .tickets
        .lock()
        .expect("stream tickets")
        .remove(&login.key(&id))
        .filter(|t| t.until > Instant::now())
        .ok_or_else(missing)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn lookup(
    state: &DownloadState,
    p: &Pipeline,
    login: &mut Lease,
    key: &str,
) -> Result<(String, Vec<Video>), ApiError> {
    let target = state.watch.streams.get(&login.key(key))?;
    login.bind(key);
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
    let status = watch_status(p, &target.hash).await?;
    Ok((
        target.hash.clone(),
        videos(
            p,
            status,
            Some(target.manifest.clone()),
            Some(&target.folder),
        )?,
    ))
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
