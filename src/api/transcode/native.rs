//! One native VOD rendition per ordinary playback link. Always reauthorize before
//! looking it up. Never substitute a cut from a different muxer mid-playlist.
use super::*;
use crate::probe::pieria::totals::{Job, Outcome};
use crate::{media_source, probe::pieria::source::hls};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};
use tokio::sync::{OnceCell, Semaphore};

// A plan is small and can be made again, so dropping one never ends a paused viewer's playback:
// the next part's request prepares the same cuts under the same names.
const IDLE: Duration = Duration::from_secs(3600);
const CAPACITY: usize = 64;
/// How many parts in a row may fail before the link's playlists go back to FFmpeg.
const FAILURES: u32 = 3;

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
            work: Semaphore::new(3),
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
    /// Parts that failed since the last that didn't.
    failures: std::sync::atomic::AtomicU32,
}

impl Session {
    /// Counts a part that failed. One can be a slow disk, and a player asks again.
    fn failure(&self) {
        use std::sync::atomic::Ordering;
        if self.failures.fetch_add(1, Ordering::AcqRel) + 1 >= FAILURES {
            self.failed.store(true, Ordering::Release);
        }
    }

    fn success(&self) {
        self.failures.store(0, std::sync::atomic::Ordering::Release);
    }
}

/// What a plan's part names come from: the link, and the exact file it plays.
fn seed(key: &[u8], version: &Version) -> Vec<u8> {
    let Version {
        row: (id, size, modified_at),
        device,
        inode,
        change: (seconds, nanoseconds),
    } = version;
    let file = format!("{id} {size} {modified_at} {device} {inode} {seconds} {nanoseconds} ");
    [file.as_bytes(), key].concat()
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
    /// The link's session, or a new one. When there's no room, the one unused longest makes
    /// way; None when all are in use.
    fn session(&self, key: &[u8]) -> Option<Arc<Session>> {
        let mut sessions = self.sessions.lock().expect("no holder panics");
        sessions
            .retain(|_, (last, session)| last.elapsed() < IDLE || Arc::strong_count(session) > 1);
        if let Some((last, session)) = sessions.get_mut(key) {
            *last = Instant::now();
            return Some(session.clone());
        }
        if sessions.len() >= CAPACITY {
            let oldest = sessions
                .iter()
                .filter(|(_, (_, session))| Arc::strong_count(session) == 1)
                .min_by_key(|(_, (last, _))| *last)
                .map(|(key, _)| key.clone())?;
            sessions.remove(&oldest);
        }
        let session = Arc::new(Session::default());
        sessions.insert(key.to_vec(), (Instant::now(), session.clone()));
        Some(session)
    }

    /// Waits a while for one of the few jobs allowed at once.
    async fn slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        tokio::time::timeout(Duration::from_secs(15), self.work.acquire())
            .await
            .ok()
            .and_then(Result::ok)
    }

    fn can_copy(copy: &transcode::Plan, file: &LoadedFile) -> bool {
        !(copy.burn.is_some()
            || copy.height.is_some()
            || copy.tonemap
            || (copy.dolby_vision_only && !copy.dolby_vision)
            || !hls::eligible(copy, file.media.as_ref()))
    }

    /// Whether a helper is set (`MELETE_PIERIA_REMUX`).
    pub(super) fn is_on(&self) -> bool {
        self.program.is_some()
    }

    pub(super) async fn check_required_copy(
        &self,
        file: &LoadedFile,
        copy: &transcode::Plan,
    ) -> Result<(), ApiError> {
        let unsupported = || delivery::unavailable(copy);
        let program = self
            .program
            .as_ref()
            .filter(|_| Self::can_copy(copy, file))
            .ok_or_else(unsupported)?;
        let _permit = self
            .slot()
            .await
            .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "remux busy"))?;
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
            // Verify a real cut before committing the player to this muxer.
            plan.segment(program, source, 0).await?;
            Some(plan)
        };
        let result = tokio::time::timeout(Duration::from_secs(8), check).await;
        Job::Preparation.record(match &result {
            Ok(Some(_)) => Outcome::Used,
            Ok(None) => Outcome::Declined,
            Err(_) => Outcome::TimedOut,
        });
        result.ok().flatten()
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
        let decline = |why| {
            if playlist {
                Job::Playlist.record(why);
            }
            Ok(None)
        };
        if (!playlist && !name.contains('-')) || !Self::can_copy(copy, file) {
            return decline(Outcome::Bypassed);
        }
        let Some(session) = self.session(key) else {
            return decline(Outcome::Busy);
        };
        if session.failed.load(std::sync::atomic::Ordering::Acquire)
            || matches!(session.opened.get(), Some(None))
        {
            return decline(Outcome::Declined);
        }
        // Keep only the plan and optional initialization map between requests. Check the opened
        // descriptor against the file for which the playlist was issued.
        // A playlist can still be FFmpeg's when there's no room or the file can't be read here.
        // A part can't, as its name is of a cut only this can make.
        let Some(_permit) = self.slot().await else {
            if playlist {
                return decline(Outcome::Busy);
            }
            return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "remux busy"));
        };
        let opened = media_source::open_local(&copy.input).await.ok();
        let Some((source, meta)) =
            opened.filter(|(_, meta)| i64::try_from(meta.len()).ok() == Some(file.size))
        else {
            return if playlist {
                decline(Outcome::Read)
            } else {
                Err(missing())
            };
        };
        let version = Version {
            row: (file.id, file.size, file.modified_at),
            device: meta.dev(),
            inode: meta.ino(),
            change: (meta.ctime(), meta.ctime_nsec()),
        };
        session
            .opened
            .get_or_init(|| async {
                let plan = Self::preflight(program, source.as_ref(), file, copy).await;
                Some((version, plan?.named(&seed(key, &version))))
            })
            .await;
        let Some(Some((expected, plan))) = session.opened.get() else {
            return decline(Outcome::Declined);
        };
        if expected != &version {
            session
                .failed
                .store(true, std::sync::atomic::Ordering::Release);
            return if playlist {
                decline(Outcome::Read)
            } else {
                Err(missing())
            };
        }
        if playlist {
            Job::Playlist.record(Outcome::Used);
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
            Some(bytes) => {
                Job::Segment.record(Outcome::Used);
                session.success();
                Ok(Some(response(plan.mime(), bytes)))
            }
            None => {
                Job::Segment.record(Outcome::Declined);
                session.failure();
                Err(ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "remux failed; reopen the playlist",
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_shelf_drops_the_one_unused_longest_and_never_one_in_use() {
        let library = Library {
            program: None,
            work: Semaphore::new(1),
            sessions: Mutex::default(),
        };
        let playing = library.session(&[0, 0]).unwrap();
        for n in 1..CAPACITY {
            library.session(&[0, n as u8]).unwrap();
        }
        library.session(&[1, 0]).unwrap();
        let sessions = library.sessions.lock().unwrap();
        assert_eq!(sessions.len(), CAPACITY);
        assert!(Arc::ptr_eq(&sessions[&vec![0, 0]].1, &playing));
        assert!(!sessions.contains_key(&vec![0, 1]));
        assert!(sessions.contains_key(&vec![1, 0]));
    }

    #[test]
    fn only_failures_in_a_row_give_a_link_back_to_ffmpeg() {
        let session = Session::default();
        let failed = || session.failed.load(std::sync::atomic::Ordering::Acquire);
        for _ in 0..3 {
            session.failure();
            session.failure();
            session.success();
        }
        assert!(!failed());
        for _ in 0..FAILURES {
            session.failure();
        }
        assert!(failed());
    }
}
