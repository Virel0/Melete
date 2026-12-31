//! Copying files over SFTP under a hidden part name that resumes, with each part file recorded so
//! removing the download deletes only its own ([`delete_partials`]).

use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use super::*;
use crate::library::health;

/// How long a copy may go without copying anything before it counts as stalled and starts
/// again where it stopped.
pub(super) const STALLED_AFTER: Duration = Duration::from_secs(10 * 60);
/// How often a copy going on is looked at.
pub(super) const WATCH_EVERY: Duration = Duration::from_secs(30);
/// How long one write to a part file may take before its library counts as not responding.
const WRITE_LIMIT: Duration = Duration::from_secs(60);
/// How long making sure a copied file reached the disk may take.
const SYNC_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Looks inside a movie's or episode's videos while they're still on the download server
/// ([`ahead`]), then copies every file of the plan under its hidden part name, checks each is what its name says
/// (unless `anyway`) and a movie's or episode's running time when `check` is given, and only then
/// puts the files in place: a download that fails a check leaves nothing in the library. Answers
/// what was left out.
pub(super) async fn copy_all(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    plan: &Plan,
    check: Option<&verify::Check>,
    anyway: bool,
) -> Result<contents::Left, Halted> {
    mounted(&plan.root).await?;
    let db = |err: sqlx::Error| Stop::Retry(format!("the database: {err}"));
    let (placed, _added): (String, i64) =
        sqlx::query_as("SELECT placed, added_at FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .map_err(db)?;
    let placed: Vec<String> = serde_json::from_str(&placed).unwrap_or_default();
    room::enough_room(plan, id, &placed).await?;
    let connection = seedbox
        .connect()
        .await
        .map_err(|err| Stop::Retry(err.to_string()))?;
    if let Some(check) = check.filter(|_| placed.is_empty()) {
        ahead::look(pool, &connection, id, plan, check).await?;
    }
    make_dirs(pool, id, &plan.root, &plan.dir).await?;
    let mut tracker = Tracker::new(pool, id, &plan.files);
    let copied = tracker.progress();
    let mut staged = tokio::select! {
        staged = copy_files(pool, &connection, plan, id, &placed, &mut tracker) => staged?,
        stop = watch(&copied, &plan.root, STALLED_AFTER, WATCH_EVERY) => return Err(stop.into()),
    };
    let mut left = contents::Left::default();
    if !anyway {
        staged = contents::check(pool, id, staged, &mut left).await?;
    }
    let mut aside = Vec::new();
    if let Some(check) = check {
        say(pool, id, super::CHECKING).await?;
        aside = verify::check_staged(check, &staged).await?;
    }
    #[cfg(all(feature = "pieria", target_os = "linux"))]
    let cue = if let Some(check) = check.filter(|_| aside.is_empty()) {
        let seconds = check.measured.lock().ok().and_then(|m| *m);
        verify::audio::observe(&staged, seconds).await
    } else {
        None
    };
    let staged = verify::set_aside(pool, id, staged, &aside).await;
    place_all(pool, id, staged, placed).await?;
    #[cfg(all(feature = "pieria", target_os = "linux"))]
    seedbox.listening.record(id, _added, cue);
    left.other = aside.into_iter().map(|(_, why)| why).collect();
    Ok(left)
}

/// Copies each file of the plan under its part name, telling `tracker` how far it has got.
pub(super) async fn copy_files(
    pool: &SqlitePool,
    connection: &Connection,
    plan: &Plan,
    id: i64,
    placed: &[String],
    tracker: &mut Tracker<'_>,
) -> Result<Vec<Staged>, Stop> {
    let mut staged = Vec::with_capacity(plan.files.len());
    for (n, file) in plan.files.iter().enumerate() {
        let dir = match file.folder.as_str() {
            "" => plan.dir.clone(),
            folder => {
                let dir = plan.dir.join(folder);
                make_dirs(pool, id, &plan.root, &dir).await?;
                dir
            }
        };
        let message = format!("copying {} of {}: {}", n + 1, plan.files.len(), file.name);
        say(pool, id, &message).await?;
        staged.push(fetch(pool, connection, file, &dir, id, placed, tracker).await?);
        tracker.file_done(file.size).await?;
    }
    Ok(staged)
}

/// Watches a copy going on, and answers why to stop it: its library stopped responding (it
/// waits for it), or nothing was copied for `after` (it's stalled, and starts again where it
/// stopped).
pub(super) async fn watch(
    copied: &AtomicU64,
    root: &Path,
    after: Duration,
    every: Duration,
) -> Stop {
    let (mut seen, mut since) = (copied.load(Ordering::Relaxed), Instant::now());
    loop {
        tokio::time::sleep(every).await;
        if let Some(down) = health::down_at(root) {
            return Stop::Wait(waiting(&down));
        }
        let now = copied.load(Ordering::Relaxed);
        if now != seen {
            (seen, since) = (now, Instant::now());
        } else if since.elapsed() >= after {
            return Stop::Retry(format!(
                "stalled: nothing was copied for {} minutes",
                after.as_secs() / 60
            ));
        }
    }
}

/// Puts each copied file in place, recording each as soon as it is.
pub(super) async fn place_all(
    pool: &SqlitePool,
    id: i64,
    staged: Vec<Staged>,
    mut placed: Vec<String>,
) -> Result<(), Stop> {
    for file in staged {
        let Some(partial) = file.partial else {
            continue;
        };
        let target = file.target.clone();
        blocking_in(&file.target, move || {
            std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o664))?;
            place(&partial, &target)
        })
        .await?;
        // Remembered at once, so a restart knows this file is this download's own.
        placed.push(file.target.to_string_lossy().into_owned());
        sqlx::query("UPDATE downloads SET placed = ? WHERE id = ?")
            .bind(serde_json::to_string(&placed).unwrap_or_default())
            .bind(id)
            .execute(pool)
            .await
            .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
        // And which file it is, so it's known for this download's only while it's still there.
        record_placed(pool, id, &file.target).await?;
    }
    Ok(())
}

/// Updates the download's message.
pub(crate) async fn say(pool: &SqlitePool, id: i64, message: &str) -> Result<(), Stop> {
    sqlx::query("UPDATE downloads SET message = ?, updated_at = ? WHERE id = ?")
        .bind(message)
        .bind(unix_now())
        .bind(id)
        .execute(pool)
        .await
        .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
    Ok(())
}

/// Runs file-system work off the async threads: a NAS can take seconds to answer.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Stop> + Send + 'static,
) -> Result<T, Stop> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| Stop::Retry(format!("a file-system task failed: {err}")))?
}

/// Refuses a copy into the library at `root` while its folder is missing or looks unmounted:
/// writing there would fill the host's disk, and make the folder look like a library.
pub(crate) async fn mounted(root: &Path) -> Result<(), Stop> {
    let at = root.to_path_buf();
    let unmounted = blocking_in(root, move || {
        Ok(health::looks_unmounted(&at).unwrap_or(true))
    })
    .await?;
    match unmounted {
        true => Err(gone(root)),
        false => Ok(()),
    }
}

fn gone(root: &Path) -> Stop {
    Stop::Retry(format!(
        "the library folder {} is missing or empty; is the share mounted?",
        root.display()
    ))
}

/// [`blocking`] for file work in the library `path` is in: refused at once while that library
/// isn't responding, and given up on after the library check's time limit, which counts it as
/// not responding. Either way the copy waits for it.
pub(crate) async fn blocking_in<T: Send + 'static>(
    path: &Path,
    work: impl FnOnce() -> Result<T, Stop> + Send + 'static,
) -> Result<T, Stop> {
    health::within(path, health::LIMIT, work)
        .await
        .map_err(|down| Stop::Wait(waiting(&down)))?
}

/// A write into `dir`, given up on after `limit`: one that takes longer counts its library as
/// not responding, and the copy waits for it.
async fn in_time<T>(
    dir: &Path,
    limit: Duration,
    write: impl Future<Output = std::io::Result<T>>,
) -> Result<T, Stop> {
    match tokio::time::timeout(limit, write).await {
        Ok(done) => Ok(done?),
        Err(_) => {
            let why = format!(
                "a write to its folder didn't finish within {} seconds",
                limit.as_secs()
            );
            Err(match health::mark_at(dir, &why) {
                Some(down) => Stop::Wait(waiting(&down)),
                None => Stop::Retry(format!("writing to the library: {why}")),
            })
        }
    }
}

/// [`create_dirs`] for `dir` in the library at `root`, looking first, as [`mounted`] does: a
/// share can go between two files, and making the folder again under it would let the next one
/// in. It reads the disk.
pub(crate) fn create_dirs_in(root: &Path, dir: &Path) -> Result<(), Stop> {
    if health::looks_unmounted(root).unwrap_or(true) {
        return Err(gone(root));
    }
    create_dirs(dir)
}

/// Creates the destination and any folders above it that don't exist, as u=rwx,g=rwx,o=rx
/// (set after creating, since the umask would take group write away). Existing folders are
/// left as they are.
pub(crate) fn create_dirs(dir: &Path) -> Result<(), Stop> {
    if dir.is_file() {
        return Err(Stop::Fail(format!(
            "{} is a file, not a folder",
            dir.display()
        )));
    }
    let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.exists()).collect();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o775)
        .create(dir)?;
    for created in missing {
        std::fs::set_permissions(created, std::fs::Permissions::from_mode(0o775))?;
    }
    Ok(())
}

/// The longest a file's name may be, in bytes, on the file systems libraries are on.
const MAX_NAME: usize = 255;

/// The start of `text`, at most `bytes` long, never cutting a letter in two.
pub(super) fn start_of(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The hidden name a file is copied under in `dir` before it's put in place: one
/// per download, so two releases with the same file name never mix. Scans skip it.
pub(crate) fn partial_path(dir: &Path, name: &str, id: i64) -> Result<PathBuf, Stop> {
    if name.len() > MAX_NAME {
        return Err(Stop::Fail(format!(
            "{name} is too long a name for a file (over {MAX_NAME} bytes)"
        )));
    }
    let mut partial_name = format!(".{name}.{id}.melete-part");
    // Too long with what's added: its start, and enough of its hash to tell it from another's.
    if partial_name.len() > MAX_NAME {
        let hash = Sha256::digest(name.as_bytes());
        let hash: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        partial_name = format!(".{}~{hash}.{id}.melete-part", start_of(name, 150));
    }
    Ok(dir.join(partial_name))
}

/// Records a part file of the download's, before it's created (`downloads.partials`).
pub(crate) async fn record_partial(pool: &SqlitePool, id: i64, partial: &Path) -> Result<(), Stop> {
    let path = partial.to_string_lossy();
    sqlx::query(
        "UPDATE downloads SET partials = json_insert(partials, '$[#]', ?1)
         WHERE id = ?2 AND NOT EXISTS (SELECT 1 FROM json_each(partials) WHERE value = ?1)",
    )
    .bind(path.as_ref())
    .bind(id)
    .execute(pool)
    .await
    .map_err(|err| Stop::Retry(format!("the database: {err}")))?;
    Ok(())
}

/// A file copied home under its part name and not yet in place.
pub(super) struct Staged {
    /// Its name in the library.
    pub(super) name: String,
    /// Its part file; None when this download had placed it already.
    pub(super) partial: Option<PathBuf>,
    /// Where it goes.
    pub(super) target: PathBuf,
    /// Whether it's one of the title's extras, which the running-time check passes over.
    pub(super) extra: bool,
}

/// Copies one file into `dir` under its part name, resuming a partial copy, telling `tracker`
/// how far it has got; it's put in place once every file is copied and checked.
pub(super) async fn fetch(
    pool: &SqlitePool,
    connection: &Connection,
    file: &Planned,
    dir: &Path,
    id: i64,
    placed: &[String],
    tracker: &mut Tracker<'_>,
) -> Result<Staged, Stop> {
    let target = dir.join(&file.name);
    let target_name = target.to_string_lossy().into_owned();
    let staged = |partial| Staged {
        name: file.name.clone(),
        partial,
        target: target.clone(),
        extra: file.folder == EXTRAS,
    };
    // Anything at the name (a file, a folder, even a dangling link) stops the copy, unless this
    // download put it there itself (and a restart came before the database heard).
    let at = target.clone();
    let existing = blocking_in(dir, move || Ok(std::fs::symlink_metadata(&at).map(|_| ()))).await?;
    match existing {
        Ok(()) if placed.contains(&target_name) => return Ok(staged(None)),
        Ok(()) => {
            return Err(Stop::Fail(format!(
                "{} is already there and isn't this file; Melete doesn't replace files",
                target.display()
            )));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let partial = partial_path(dir, &file.name, id)?;
    // Recorded before it exists, so removing the download can delete it.
    record_partial(pool, id, &partial).await?;

    let sftp = &connection.sftp;
    check_remote(sftp, file).await?;

    let (local, done) = open_partial(dir, &partial, file).await?;
    // An earlier copy's part file counts from the start.
    tracker.copying(done, true).await?;
    let done = fetch_rest(sftp, file, dir, local, done, tracker).await?;
    let at = partial.clone();
    let written = blocking_in(dir, move || Ok(std::fs::symlink_metadata(&at)?.len())).await?;
    if done != file.size || written != file.size {
        return Err(Stop::Retry(format!(
            "{} came out {written} bytes, not {}",
            file.name, file.size
        )));
    }
    Ok(staged(Some(partial)))
}

/// An error from the download server, as a stop that's retried later.
fn seedbox_error(err: impl std::fmt::Display) -> Stop {
    Stop::Retry(format!("the download server: {err}"))
}

/// Checks the file on the seedbox is a regular file of the size Deluge reported.
pub(super) async fn check_remote(
    sftp: &russh_sftp::client::SftpSession,
    file: &Planned,
) -> Result<(), Stop> {
    let remote = sftp
        .symlink_metadata(file.remote.clone())
        .await
        .map_err(seedbox_error)?;
    // file_type compares the type exactly; is_regular() also says yes for links (their type
    // bits include the regular file's).
    if !remote.file_type().is_file() {
        return Err(Stop::Fail(format!(
            "{} on the download server isn't a regular file (a link, say); Melete only fetches files",
            file.remote
        )));
    }
    if remote.len() != file.size {
        return Err(Stop::Retry(format!(
            "{} on the download server is {} bytes, not the {} Deluge reported",
            file.remote,
            remote.len(),
            file.size
        )));
    }
    Ok(())
}

/// Opens the part file in `dir` for writing, never through a link, cut back to what an earlier
/// copy left of this file; returns it with how many bytes it keeps.
async fn open_partial(
    dir: &Path,
    partial: &Path,
    file: &Planned,
) -> Result<(tokio::fs::File, u64), Stop> {
    let (partial, size) = (partial.to_path_buf(), file.size);
    let (local, done) = blocking_in(dir, move || {
        let mut done = std::fs::symlink_metadata(&partial)
            .map(|m| m.len())
            .unwrap_or(0);
        if done > size {
            done = 0;
        }
        // Never through a link: the partial is Melete's own file or nothing.
        let mut local = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&partial)
            .map_err(|err| match err.raw_os_error() {
                Some(libc::ELOOP) => Stop::Fail(format!(
                    "{} is a link; Melete won't write through it",
                    partial.display()
                )),
                _ => Stop::from(err),
            })?;
        local.set_len(done)?;
        std::io::Seek::seek(&mut local, std::io::SeekFrom::Start(done))?;
        Ok((local, done))
    })
    .await?;
    Ok((tokio::fs::File::from_std(local), done))
}

/// Copies the rest of the file from the seedbox into the part file and makes sure it reached
/// the disk, telling `tracker` as it goes; returns how many bytes were copied in all.
async fn fetch_rest(
    sftp: &russh_sftp::client::SftpSession,
    file: &Planned,
    dir: &Path,
    mut local: tokio::fs::File,
    mut done: u64,
    tracker: &mut Tracker<'_>,
) -> Result<u64, Stop> {
    let mut source = sftp
        .open(file.remote.clone())
        .await
        .map_err(seedbox_error)?;
    source
        .seek(std::io::SeekFrom::Start(done))
        .await
        .map_err(seedbox_error)?;
    let mut buffer = vec![0u8; 256 * 1024];
    while done < file.size {
        let read = source.read(&mut buffer).await;
        let read = read.map_err(|e| seedbox_error(format!("reading {}: {e}", file.remote)))?;
        if read == 0 {
            break;
        }
        let take = read.min((file.size - done) as usize);
        in_time(dir, WRITE_LIMIT, local.write_all(&buffer[..take])).await?;
        done += take as u64;
        tracker.copying(done, false).await?;
    }
    // tokio writes in the background and reports a failed last write only on flush (sync_all
    // doesn't): a full disk must not pass for a finished copy.
    in_time(dir, WRITE_LIMIT, local.flush()).await?;
    in_time(dir, SYNC_LIMIT, local.sync_all()).await?;
    drop(local);
    Ok(done)
}
