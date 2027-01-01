//! The background tasks as an admin sees them: each one's last start and end, how it went, when
//! it runs next, and running one now where that's safe. Kept in memory since this server
//! started; a task that hasn't run since isn't running here (its service is off).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::Serialize;

use crate::db::unix_now;
use crate::jobs;

/// A background task: its name, what it does, and how it's asked to run now (none when it
/// can't be run by hand safely, or has its own way).
pub struct Task {
    /// Its name in the API.
    pub name: &'static str,
    /// What it does, in plain words.
    pub what: &'static str,
    /// What asks it to run now.
    pub wake: Option<fn()>,
}

/// Every background task, in the order the System page lists them.
pub const TASKS: [Task; 32] = [
    Task {
        name: "library",
        what: "scans the libraries on their schedule and imported folders at once, probes files, deals with replaced files and the trash, and runs TMDB matching (run now: a whole scan)",
        wake: Some(jobs::request_rescan),
    },
    Task {
        name: "tmdb-matching",
        what: "matches new titles on TMDB and refreshes the details, ratings, cast and trailers it has for them, after each scan (run now: without a scan)",
        wake: Some(|| jobs::TMDB.notify_one()),
    },
    Task {
        name: "music-matching",
        what: "matches new albums on MusicBrainz",
        wake: Some(|| jobs::MUSIC.notify_one()),
    },
    Task {
        name: "music-analysis",
        what: "measures tracks' loudness, tempo and sections for Aoide",
        wake: Some(|| jobs::ANALYSIS.notify_one()),
    },
    Task {
        name: "segments",
        what: "finds episodes' intros and credits, and movies' credits",
        wake: Some(|| jobs::SEGMENTS.notify_one()),
    },
    Task {
        name: "trickplay",
        what: "makes seek-bar previews from files' keyframes",
        wake: Some(|| jobs::TRICKPLAY.notify_one()),
    },
    Task {
        name: "same-files",
        what: "looks for files kept twice, after each scan: only files of the same size are compared, and only those that look the same are read whole",
        wake: Some(|| jobs::SAME_FILES.notify_one()),
    },
    Task {
        name: "full-check",
        what: "reads every file of the libraries from start to end to find damaged ones, while an admin has it on (Libraries); waits while someone watches",
        wake: Some(|| jobs::FULL_CHECK.notify_one()),
    },
    Task {
        name: "pieria-check",
        what: "compares how Pieria reads each film and episode with how ffprobe does, one file at a time and never while video is converted, while that's on (needs a build with it); nothing it reads is kept as the file's own",
        wake: Some(|| jobs::PIERIA_CHECK.notify_one()),
    },
    Task {
        name: "import-subtitles",
        what: "fetches from OpenSubtitles the subtitles new imports lack, in the languages set for them",
        wake: Some(|| jobs::IMPORT_SUBTITLES.notify_one()),
    },
    Task {
        name: "works",
        what: "works out composers and works of classical music",
        wake: Some(|| jobs::WORKS.notify_one()),
    },
    Task {
        name: "lyrics",
        what: "reads lyrics beside tracks and in their tags",
        wake: Some(|| jobs::LYRICS.notify_one()),
    },
    Task {
        name: "title-readings",
        what: "works out music titles' and names' readings in Latin letters, after each scan, while title readings are on",
        wake: Some(|| jobs::TITLE_READINGS.notify_one()),
    },
    Task {
        name: "title-translations",
        what: "translates music titles and names in other scripts into English through LibreTranslate, one a second, after each scan and hourly, while title translation is on",
        wake: Some(|| jobs::TITLE_TRANSLATIONS.notify_one()),
    },
    Task {
        name: "cover-colours",
        what: "works out album covers' colours",
        wake: Some(|| jobs::COVERS.notify_one()),
    },
    Task {
        name: "trailers",
        what: "downloads titles' trailers in the trailer downloader beside Melete, behind the VPN, while trailer downloads are on, one title at a time and never while video is converted",
        wake: None,
    },
    Task {
        name: "stem-splitting",
        what: "splits tracks into their parts in the stem separator beside Melete, for the Auto DJ and sing-along, while the Auto DJ is on, one track at a time and never while video is converted",
        wake: None,
    },
    Task {
        name: "following",
        what: "looks for followed artists' new albums on MusicBrainz",
        wake: Some(|| jobs::FOLLOW.notify_one()),
    },
    Task {
        name: "artist-portraits",
        what: "looks up portraits of the library's artists on Wikimedia Commons, 20 an hour, while artists' portraits are on",
        wake: Some(|| jobs::PORTRAITS.notify_one()),
    },
    Task {
        name: "album-covers",
        what: "looks up covers of the library's albums that have none on Deezer, then Apple's iTunes, by artist and title, 20 an hour, while album covers by name are on",
        wake: Some(|| jobs::ALBUM_COVERS.notify_one()),
    },
    Task {
        name: "book-series",
        what: "puts books in their series by their titles, and asks Open Library about 60 an hour whose files name none, while that's on",
        wake: Some(|| jobs::BOOK_SERIES.notify_one()),
    },
    Task {
        name: "title-vectors",
        what: "turns each movie's and series' description into a vector with the local text encoder, for search by description, titles like one and picks, while the local AI is on (needs a build with it)",
        wake: Some(|| jobs::TITLE_VECTORS.notify_one()),
    },
    Task {
        name: "machine-subtitles",
        what: "makes subtitles from the speech of videos that have none, one at a time with the local speech-to-text model, while the local AI and its subtitles are on (needs a build with it)",
        wake: Some(|| jobs::MACHINE_SUBTITLES.notify_one()),
    },
    Task {
        name: "read-along",
        what: "listens to audiobooks whose ebook is here too, one at a time with the local speech-to-text model, and works out when each sentence is read, while the local AI and this are on (needs a build with it)",
        wake: Some(|| jobs::READ_ALONG.notify_one()),
    },
    Task {
        name: "sound-vectors",
        what: "reads a few ten-second stretches of each track with the local sound encoder, for finding music by how it sounds, while the local AI and search by sound are on (needs a build with it)",
        wake: Some(|| jobs::SOUND_VECTORS.notify_one()),
    },
    Task {
        name: "machine-translations",
        what: "translates the subtitles people asked for into another language, one at a time with the local translation models, while the local AI and its translation are on (needs a build with it)",
        wake: Some(|| jobs::MACHINE_TRANSLATIONS.notify_one()),
    },
    Task {
        name: "for-you",
        what: "makes each listener's For You list from ListenBrainz, 5 an hour, while For You is on",
        wake: Some(|| jobs::FOR_YOU.notify_one()),
    },
    Task {
        name: "rss-sync",
        what: "asks every indexer for its newest releases and grabs what's wanted (run now: Sync RSS)",
        wake: None,
    },
    Task {
        name: "import-lists",
        what: "syncs the import lists (run now: each list's sync)",
        wake: None,
    },
    Task {
        name: "offline-copies",
        what: "makes the offline copies asked for, while they're turned on, and deletes those whose time is up",
        wake: None,
    },
    Task {
        name: "gpu-check",
        what: "tests the GPU encoder, at startup and after a run failed on it, falling back to the CPU while it fails",
        wake: None,
    },
    Task {
        name: "backup",
        what: "copies the database once a day (run now: `melete backup` on the server)",
        wake: None,
    },
];

/// How a task has gone since this server started.
#[derive(Debug, Clone, Default)]
struct Runs {
    running: bool,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    result: Option<String>,
    next_at: Option<i64>,
    progress: Vec<Progress>,
}

/// How far one step of a running task has got, such as probing files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// The step, in plain words.
    pub what: &'static str,
    /// Items done so far.
    pub done: usize,
    /// Items in this run.
    pub total: usize,
    /// Of those done, the ones that failed.
    pub failed: usize,
}

static RUNS: LazyLock<Mutex<HashMap<&'static str, Runs>>> = LazyLock::new(Default::default);

fn runs() -> std::sync::MutexGuard<'static, HashMap<&'static str, Runs>> {
    // A panic while held leaves nothing half-written worth refusing.
    RUNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Notes a task that runs in this server waiting for its first run: due `next_in` from now, or
/// with `None` only when asked (it's [`ready`]). Either way it's shown as on, not as off.
pub fn waiting(name: &'static str, next_in: Option<Duration>) {
    match next_in {
        Some(next_in) => scheduled(name, next_in),
        None => ready(name),
    }
}

/// Notes a task waiting for its first run, `next_in` from now.
pub fn scheduled(name: &'static str, next_in: Duration) {
    let mut all = runs();
    let task = all.entry(name).or_default();
    task.next_at = Some(unix_now() + next_in.as_secs() as i64);
}

/// What a failed run says: never the error itself, which may name an address; the server's
/// log has it.
pub fn failed() -> Option<String> {
    Some("failed; the server's log says why".into())
}

/// Notes a task that runs in this server but only when asked, so it's shown as ready before its
/// first run. What's known of earlier runs is kept.
pub fn ready(name: &'static str) {
    runs().entry(name).or_default();
}

/// Notes a task that no longer runs in this server, as when its service was turned off.
pub fn inactive(name: &'static str) {
    runs().remove(name);
}

/// Notes a task starting.
pub fn started(name: &'static str) {
    let mut all = runs();
    let task = all.entry(name).or_default();
    task.running = true;
    task.started_at = Some(unix_now());
    task.next_at = None;
}

/// Notes a run of a task once it's done, from `started_at`, and how it went: for a task that
/// looks often and only sometimes has something to do.
pub fn ran(name: &'static str, started_at: i64, result: String) {
    let mut all = runs();
    let task = all.entry(name).or_default();
    task.started_at = Some(started_at);
    task.finished_at = Some(unix_now());
    task.result = Some(result);
}

/// Notes how far the step `what` of a running task has got, or with `None` that it's over. A
/// task this server hasn't started isn't shown running for it.
pub fn progress(name: &'static str, what: &'static str, now: Option<Progress>) {
    let mut all = runs();
    if let Some(task) = all.get_mut(name) {
        task.progress.retain(|p| p.what != what);
        task.progress.extend(now);
    }
}

/// Notes how a task that works through a backlog in its own loop stands, from its counts:
/// running while `done` is short of `total`, with its progress as the step `what`; finished,
/// with `summary`, once it has caught up; not running in this server while it's `on` is false.
pub fn backlog(
    name: &'static str,
    what: &'static str,
    on: bool,
    (done, total, failed): (usize, usize, usize),
    summary: impl FnOnce() -> String,
) {
    let mut all = runs();
    if !on {
        all.remove(name);
        return;
    }
    let now = unix_now();
    let task = all.entry(name).or_default();
    if done < total {
        if !task.running {
            task.running = true;
            task.started_at = Some(now);
            task.next_at = None;
        }
        task.progress = vec![Progress {
            what,
            done,
            total,
            failed,
        }];
    } else if task.running || task.result.is_none() {
        task.running = false;
        task.finished_at = Some(now);
        task.result = Some(summary());
        task.progress.clear();
    }
}

/// Notes a task finishing, how it went (`None` for fine), and when it runs next on its own.
pub fn finished(name: &'static str, result: Option<String>, next_in: Option<Duration>) {
    let now = unix_now();
    let mut all = runs();
    let task = all.entry(name).or_default();
    task.running = false;
    task.finished_at = Some(now);
    task.result = Some(result.unwrap_or_else(|| "done".into()));
    task.next_at = next_in.map(|d| now + d.as_secs() as i64);
}

/// A task as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskView {
    /// Its name.
    pub name: &'static str,
    /// What it does.
    pub what: &'static str,
    /// Whether it's running now.
    pub running: bool,
    /// Whether it runs in this server; false when its service is off.
    pub active: bool,
    /// When its last run started, in Unix seconds.
    pub last_started_at: Option<i64>,
    /// When its last run ended.
    pub last_finished_at: Option<i64>,
    /// How the last run went, in plain words.
    pub result: Option<String>,
    /// When it runs next on its own, when it has a schedule.
    pub next_at: Option<i64>,
    /// Whether it can be run now from here.
    pub can_run: bool,
    /// How far each of its steps running now has got; empty when none is.
    pub progress: Vec<Progress>,
}

/// Every task, in [`TASKS`]' order.
pub fn list() -> Vec<TaskView> {
    let all = runs();
    TASKS
        .iter()
        .map(|task| {
            let runs = all.get(task.name).cloned().unwrap_or_default();
            TaskView {
                name: task.name,
                what: task.what,
                running: runs.running,
                active: all.contains_key(task.name),
                last_started_at: runs.started_at,
                last_finished_at: runs.finished_at,
                result: runs.result,
                next_at: runs.next_at,
                can_run: task.wake.is_some(),
                progress: runs.progress,
            }
        })
        .collect()
}

/// Why a task wasn't run now.
#[derive(Debug, PartialEq, Eq)]
pub enum NotRun {
    NotFound,
    /// It can't be run from here (it has its own way, or none).
    NotByHand,
    /// It isn't running in this server: its service is off.
    Inactive,
    /// It's running now; a second run at once isn't started.
    Running,
}

/// Runs a task now: wakes it, so it runs once more as soon as it can.
pub fn run_now(name: &str) -> Result<(), NotRun> {
    let task = TASKS
        .iter()
        .find(|t| t.name == name)
        .ok_or(NotRun::NotFound)?;
    let wake = task.wake.ok_or(NotRun::NotByHand)?;
    let all = runs();
    match all.get(task.name) {
        None => Err(NotRun::Inactive),
        Some(runs) if runs.running => Err(NotRun::Running),
        Some(_) => {
            wake();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
