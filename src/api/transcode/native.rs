//! One native VOD rendition per ordinary playback link. Always reauthorize before
//! looking it up. Never substitute a cut from a different muxer mid-playlist.
use super::*;
use crate::{media_source, probe::pieria::source::hls};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};
use tokio::sync::{OnceCell, Semaphore};

const IDLE: Duration = Duration::from_secs(300);
const CAPACITY: usize = 16;

type Sessions = HashMap<Vec<u8>, (Instant, Arc<Session>)>;

pub(super) struct Library {
    program: Option<PathBuf>,
    work: Semaphore,
    sessions: Mutex<Sessions>,
}

// An optional native transport must never change the playlist or
// resource names used by the ordinary fallback after a failed preflight.
pub(super) fn candidate(
    plan: transcode::Plan,
    settings: &Settings,
    file: &LoadedFile,
) -> (transcode::Plan, Option<transcode::Plan>) {
    if settings.avc_fmp4 == Some(true)
        && plan.codec == VideoCodec::Copy
        && !plan.fmp4
        && plan.channels == 8
        && plan.audio.is_some()
        && plan.audio_codec == transcode::AudioCodec::Aac
        && file
            .media
            .as_ref()
            .is_some_and(|m| matches!(m.video.as_slice(), [v] if v.codec == "h264"))
    {
        let mut alternate = plan.clone();
        alternate.fmp4 = true;
        (alternate, Some(plan))
    } else {
        (plan, None)
    }
}

impl Default for Library {
    fn default() -> Self {
        Self {
            program: std::env::var_os("MELETE_PIERIA_REMUX")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            work: Semaphore::new(2),
            sessions: Mutex::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Version {
    row: FileVersion,
    device: u64,
    inode: u64,
    change: (i64, i64),
}

#[derive(Default)]
struct Session {
    // Remember unsuccessful preparation as well. Concurrent playlist reads
    // must agree on the generation and must not repeat a failed preflight.
    opened: OnceCell<Option<(Version, hls::Plan)>>,
    failed: std::sync::atomic::AtomicBool,
}

fn missing() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "reopen the playlist")
}

fn response(mime: &'static str, bytes: impl IntoResponse) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response()
}

impl Library {
    fn session(&self, key: &[u8], create: bool) -> Option<Arc<Session>> {
        let mut sessions = self.sessions.lock().expect("no holder panics");
        sessions
            .retain(|_, (last, session)| last.elapsed() < IDLE || Arc::strong_count(session) > 1);
        if let Some((last, session)) = sessions.get_mut(key) {
            *last = Instant::now();
            return Some(session.clone());
        }
        if !create || sessions.len() >= CAPACITY {
            return None;
        }
        let session = Arc::new(Session::default());
        sessions.insert(key.to_vec(), (Instant::now(), session.clone()));
        Some(session)
    }

    fn can_copy(copy: &transcode::Plan, file: &LoadedFile) -> bool {
        !(copy.burn.is_some()
            || copy.audio_filter.is_some()
            || copy.height.is_some()
            || copy.tonemap
            || (copy.dolby_vision_only && !copy.dolby_vision)
            || !hls::eligible(copy, file.media.as_ref()))
    }

    pub(super) async fn check_headers(
        &self,
        file: &LoadedFile,
        copy: &transcode::Plan,
    ) -> Result<(), ApiError> {
        let unsupported =
            || unprocessable("could not rebuild Dolby Vision headers; ask for hevc or h264");
        let program = self
            .program
            .as_ref()
            .filter(|_| Self::can_copy(copy, file))
            .ok_or_else(unsupported)?;
        let _permit = self
            .work
            .try_acquire()
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "remux busy"))?;
        let (source, meta) = media_source::open_local(&copy.input)
            .await
            .map_err(|_| missing())?;
        if i64::try_from(meta.len()).ok() != Some(file.size) {
            return Err(missing());
        }
        Self::preflight(program, source.as_ref(), file, copy)
            .await
            .ok_or_else(unsupported)?;
        Ok(())
    }

    async fn preflight(
        program: &std::path::Path,
        source: &dyn media_source::MediaSource,
        file: &LoadedFile,
        copy: &transcode::Plan,
    ) -> Option<hls::Plan> {
        let check = async {
            let plan = hls::prepare(program, source, file.media.as_ref()?, copy).await?;
            plan.segment(program, source, 0).await?;
            Some(plan)
        };
        tokio::time::timeout(Duration::from_secs(8), check)
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn serve(
        &self,
        key: &[u8],
        name: &str,
        file: &LoadedFile,
        copy: &transcode::Plan,
    ) -> Result<Option<Response>, ApiError> {
        let playlist = name == "main.m3u8";
        let Some(program) = &self.program else {
            return Ok(None);
        };
        if (!playlist && !name.contains('-')) || !Self::can_copy(copy, file) {
            return Ok(None);
        }
        let Some(session) = self.session(key, playlist) else {
            return Ok(None);
        };
        if session.failed.load(std::sync::atomic::Ordering::Acquire)
            || matches!(session.opened.get(), Some(None))
        {
            return Ok(None);
        }
        // Keep only the plan and optional initialization map between requests. Check the opened
        // descriptor against the file for which the playlist was issued.
        let _permit = tokio::time::timeout(Duration::from_secs(5), self.work.acquire())
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "remux busy"))?;
        let (source, meta) = media_source::open_local(&copy.input)
            .await
            .map_err(|_| missing())?;
        if i64::try_from(meta.len()).ok() != Some(file.size) {
            return Err(missing());
        }
        let version = Version {
            row: (file.id, file.size, file.modified_at),
            device: meta.dev(),
            inode: meta.ino(),
            change: (meta.ctime(), meta.ctime_nsec()),
        };
        if playlist {
            session
                .opened
                .get_or_init(|| async {
                    let plan = Self::preflight(program, source.as_ref(), file, copy).await;
                    Some((version, plan?))
                })
                .await;
        }
        let Some(Some((expected, plan))) = session.opened.get() else {
            return Ok(None);
        };
        if expected != &version {
            session
                .failed
                .store(true, std::sync::atomic::Ordering::Release);
            return if playlist { Ok(None) } else { Err(missing()) };
        }
        if playlist {
            return Ok(Some(response(
                "application/vnd.apple.mpegurl",
                plan.playlist(),
            )));
        }
        if let Some(init) = plan.initialization(name) {
            return Ok(Some(response("video/mp4", init)));
        }
        let n = plan.index(name).ok_or_else(missing)?;
        match plan.segment(program, source.as_ref(), n).await {
            Some(bytes) => Ok(Some(response(plan.mime(), bytes))),
            None => {
                session
                    .failed
                    .store(true, std::sync::atomic::Ordering::Release);
                Err(ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "remux failed; reopen the playlist",
                ))
            }
        }
    }
}
