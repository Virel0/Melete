//! Looking inside a download's videos while they're still on the download server, so one that
//! can't be used (another film's running time, or no audio or subtitles the profile needs) is
//! found out before tens of gigabytes are copied home for nothing.
//!
//! Only each video's start and end are read, into a file in memory as long as the video with a
//! hole between: what a video holds and how long it runs is written there, and ffprobe finds
//! both at the places they'd be in the whole file. This only ever says no early. A video that
//! can't be understood from its ends is copied and checked whole, as is every one that passes.

use std::io::{Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;

use super::*;
use crate::probe::{self, MediaInfo};

const MIB: u64 = 1024 * 1024;
/// How much of a video's start is read: more than ffprobe looks through to know its streams.
const START: u64 = 8 * MIB;
/// How much when that wasn't enough: anime often carries its fonts before the picture starts.
const LONGER_START: u64 = 48 * MIB;
/// How much of its end: where some formats keep what they hold, and others their last moment.
const END: u64 = MIB;
/// A longer start is read only of a video this many times as long, so it stays a small part.
const WORTH_IT: u64 = 8;
/// How long looking inside one video may take before it's left to the check after copying.
const LIMIT: Duration = Duration::from_secs(90);

/// Stops the download when its videos plainly can't be used, by the rules they're checked by
/// once copied. Anything unclear passes, as does a download partly copied already.
pub(super) async fn look(
    pool: &SqlitePool,
    connection: &Connection,
    id: i64,
    plan: &Plan,
    check: &verify::Check,
) -> Result<(), Stop> {
    let Some(ffprobe) = check.ffprobe.as_deref() else {
        return Ok(());
    };
    if (check.expected.is_none() && check.needs.is_none()) || begun(pool, id).await? {
        return Ok(());
    }
    let named = |kinds: &[&str]| -> Vec<&Planned> {
        let of_kind = |f: &&Planned| has_extension(&f.name, kinds) && f.folder != EXTRAS;
        plan.files.iter().filter(of_kind).collect()
    };
    let videos = named(VIDEO);
    let beside: Vec<&str> = plan
        .files
        .iter()
        .filter(|f| has_extension(&f.name, SUBTITLES))
        .map(|f| f.name.as_str())
        .collect();
    let mut durations = Vec::with_capacity(videos.len());
    for (n, video) in videos.iter().enumerate() {
        let message = format!(
            "looking inside {} of {} before copying: {}",
            n + 1,
            videos.len(),
            video.name
        );
        say(pool, id, &message).await?;
        let Ok(Some(info)) =
            tokio::time::timeout(LIMIT, inside(&connection.sftp, ffprobe, video)).await
        else {
            tracing::debug!(download = id, "a video is left to the check after copying");
            return Ok(());
        };
        if let Some(needed) = &check.needs
            && let Some(why) = needs::lacking(&video.name, &info, &beside, needed)
        {
            return Err(Stop::Unsuitable(why));
        }
        match info.duration_seconds.filter(|s| *s > 0.0) {
            Some(seconds) if !info.video.is_empty() => {
                durations.push((video.name.as_str(), seconds));
            }
            _ => return Ok(()),
        }
    }
    verify::fits(check, &durations).map(|_aside| ())
}

/// Whether some of the download was copied before: it was looked at then.
async fn begun(pool: &SqlitePool, id: i64) -> Result<bool, Stop> {
    sqlx::query_scalar("SELECT partials <> '[]' FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|err| Stop::Retry(format!("the database: {err}")))
}

/// What a video on the download server holds, by its two ends; None when they don't say.
pub(super) async fn inside(
    sftp: &russh_sftp::client::SftpSession,
    ffprobe: &Path,
    video: &Planned,
) -> Option<MediaInfo> {
    check_remote(sftp, video).await.ok()?;
    let mut remote = sftp.open(video.remote.clone()).await.ok()?;
    let mut ends = in_memory(video.size).ok()?;
    let start = START.min(video.size);
    carry(&mut remote, &mut ends, 0, start).await.ok()?;
    let end = video.size.saturating_sub(END).max(start);
    carry(&mut remote, &mut ends, end, video.size).await.ok()?;
    // By this process's number: ffprobe has descriptors of its own.
    let path = format!("/proc/{}/fd/{}", std::process::id(), ends.as_raw_fd());
    let path = Path::new(&path);
    let understood = |info: &MediaInfo| !info.video.is_empty() && info.duration_seconds.is_some();
    match probe::probe(ffprobe, path).await {
        Ok(info) if understood(&info) => return Some(info),
        // Whatever ffprobe made of it, a small video has no more to show.
        _ if video.size / WORTH_IT < LONGER_START => return None,
        _ => {}
    }
    carry(&mut remote, &mut ends, start, LONGER_START)
        .await
        .ok()?;
    probe::probe(ffprobe, path).await.ok().filter(understood)
}

/// Copies the bytes `from` up to `to` of a remote file to the same place in the one in memory.
async fn carry(
    remote: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncSeek + Unpin),
    ends: &mut std::fs::File,
    from: u64,
    to: u64,
) -> std::io::Result<()> {
    remote.seek(SeekFrom::Start(from)).await?;
    ends.seek(SeekFrom::Start(from))?;
    let mut part = remote.take(to - from);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match part.read(&mut buffer).await? {
            0 if part.limit() == 0 => return Ok(()),
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            read => ends.write_all(&buffer[..read])?,
        }
    }
}

/// A file of `size` bytes in memory that takes up only what's written to it, and is gone when
/// it's closed. The container's own folders can't be written to, and a library is no place for
/// this.
#[cfg(target_os = "linux")]
fn in_memory(size: u64) -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    // SAFETY: the name is a C string that outlives the call.
    let fd = unsafe { libc::memfd_create(c"melete-ahead".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the call above just made this descriptor, and nothing else has it.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.set_len(size)?;
    Ok(file)
}

#[cfg(not(target_os = "linux"))]
fn in_memory(_size: u64) -> std::io::Result<std::fs::File> {
    Err(ErrorKind::Unsupported.into())
}
