//! Comics in RAR and 7-Zip (CBR and CB7), read as if they were ZIPs. `bsdtar`, libarchive's own
//! program, writes the archive out again as a ZIP of the same files, not compressed, and that
//! is read as any CBZ is ([`super::archive`]), with the same caps and the same distrust of
//! names. The program gets the archive on its standard input and answers on its output, so it
//! never writes a file itself; it has no environment, can't gain rights, and its memory, time
//! and output are limited, so a hostile archive takes down only that process.
//!
//! What it wrote is kept while its comic is being read, in files that have no name any more:
//! they go when Melete stops, however it stops.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;

use super::archive::Archive;

/// Where Debian, which the image is built on, puts it.
const PROGRAM: &str = "/usr/bin/bsdtar";
/// Most bytes one comic may unpack to, and most that are kept of the comics being read.
const MOST_UNPACKED: u64 = 2 << 30;
/// How long unpacking may take, by the clock (a network share can be slow) and on the
/// processor, and the memory it may map.
const LIMIT: Duration = Duration::from_secs(10 * 60);
const CPU_SECONDS: u64 = 300;
const MOST_MEMORY: u64 = 2 << 30;
/// How much the program writes at once, and how long the record that ends a ZIP is.
const BLOCK: u64 = 10_240;
const END_RECORD: u64 = 22;

/// Where what's unpacked is written; set once at start.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Notes the folder unpacked comics are written in.
pub fn set_folder(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// Whether CBR and CB7 can be read here: the program is there.
pub fn can_read() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| Path::new(PROGRAM).is_file())
}

/// Unpacking failed this once (no space, or it took too long), rather than the archive being
/// one that can't be read.
#[derive(Debug)]
struct NotNow(String);

impl std::fmt::Display for NotNow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotNow {}

/// Whether `err` says reading an archive failed only this once.
pub fn not_now(err: &anyhow::Error) -> bool {
    err.downcast_ref::<NotNow>().is_some()
}

/// Whether what the file starts with says RAR or 7-Zip, whatever its name says.
fn needs_unpacking(file: &mut File) -> std::io::Result<bool> {
    let mut start = Vec::new();
    file.take(8).read_to_end(&mut start)?;
    std::io::Seek::rewind(file)?;
    Ok(start.starts_with(b"Rar!\x1a\x07") || start.starts_with(b"7z\xbc\xaf\x27\x1c"))
}

/// Opens the comic at `path`, a ZIP, a RAR or a 7-Zip archive, for reading it once.
///
/// # Errors
///
/// It isn't one of those, can't be read, or ([`not_now`]) couldn't be unpacked this time.
pub fn open(path: &Path) -> anyhow::Result<Archive> {
    let mut file = File::open(path)?;
    if needs_unpacking(&mut file)? {
        Archive::from_file(Arc::new(unpack(file)?))
    } else {
        Archive::from_file(Arc::new(file))
    }
}

/// A comic as it was when it was unpacked: its path, size, and when it was last changed.
type Stamp = (PathBuf, u64, i64, i64);

/// One comic that's being read, unpacked by whoever asks for it first while others wait.
struct Kept {
    stamp: Stamp,
    file: Mutex<Option<Arc<File>>>,
}

/// The comics being read, the last one asked for at the end.
static KEPT: Mutex<Vec<Arc<Kept>>> = Mutex::new(Vec::new());

/// Opens the comic at `path` as [`open`] does, keeping what was unpacked for the next page.
///
/// # Errors
///
/// As [`open`].
pub fn open_to_read(path: &Path) -> anyhow::Result<Archive> {
    let mut file = File::open(path)?;
    if !needs_unpacking(&mut file)? {
        return Archive::from_file(Arc::new(file));
    }
    let meta = file.metadata()?;
    let stamp = (
        path.to_path_buf(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
    );
    let kept = {
        let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = match all.iter().position(|k| k.stamp == stamp) {
            Some(at) => all.remove(at),
            None => {
                // An older copy of the same file won't be asked for again.
                all.retain(|k| k.stamp.0 != stamp.0);
                Arc::new(Kept {
                    stamp,
                    file: Mutex::new(None),
                })
            }
        };
        all.push(kept.clone());
        kept
    };
    let unpacked = {
        let mut slot = kept.file.lock().unwrap_or_else(PoisonError::into_inner);
        match &*slot {
            Some(unpacked) => unpacked.clone(),
            None => slot.insert(Arc::new(unpack(file)?)).clone(),
        }
    };
    let_go();
    Archive::from_file(unpacked)
}

/// Lets go of the comics read longest ago until what's kept is at most [`MOST_UNPACKED`].
fn let_go() {
    let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let size = |kept: &Arc<Kept>| {
        // One being unpacked now is counted when it's done.
        let file = kept.file.try_lock().ok()?;
        file.as_ref()?.metadata().ok().map(|m| m.len())
    };
    let mut held: u64 = all.iter().filter_map(size).sum();
    while held > MOST_UNPACKED && all.len() > 1 {
        held -= size(&all.remove(0)).unwrap_or(0);
    }
}

/// `archive` as a ZIP, in a file with no name.
fn unpack(archive: File) -> anyhow::Result<File> {
    if !can_read() {
        anyhow::bail!("reading it needs bsdtar (libarchive), which isn't installed");
    }
    let mut out = nameless().map_err(|err| NotNow(format!("nowhere to unpack it: {err}")))?;
    let mut child = command(archive)
        .spawn()
        .map_err(|err| NotNow(format!("starting bsdtar: {err}")))?;
    let mut from = child.stdout.take().context("no output")?;
    let mut said = child.stderr.take().context("no errors")?;
    // Copied on a thread of its own, so the clock is watched here; it ends when the process does.
    let copying = std::thread::spawn(move || {
        let mut from = (&mut from).take(MOST_UNPACKED + 1);
        std::io::copy(&mut from, &mut out).and_then(|bytes| out.flush().map(|()| (out, bytes)))
    });
    let saying = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = (&mut said).take(4096).read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if began.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(NotNow("unpacking it took too long".into()).into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let copied = copying
        .join()
        .map_err(|_| anyhow::anyhow!("copying its files failed"))?;
    let said = saying.join().unwrap_or_default();
    let (out, bytes) = copied.map_err(|err| NotNow(format!("no room to unpack it: {err}")))?;
    if bytes > MOST_UNPACKED {
        anyhow::bail!("it unpacks to more than {MOST_UNPACKED} bytes");
    }
    if !status.success() {
        let why = if said.to_lowercase().contains("encrypt") {
            "it's protected with a password"
        } else {
            "it's damaged, protected with a password, or one part of several"
        };
        tracing::debug!(%status, said, "bsdtar couldn't read an archive");
        anyhow::bail!("{why}");
    }
    trim(&out, bytes).map_err(|err| NotNow(format!("reading it back: {err}")))?;
    Ok(out)
}

/// Cuts `file`, of `size` bytes, at the end of its ZIP: the program fills its last block of
/// [`BLOCK`] bytes with zeros.
fn trim(file: &File, size: u64) -> std::io::Result<()> {
    let from = size.saturating_sub(BLOCK + END_RECORD);
    let mut tail = vec![0; usize::try_from(size - from).unwrap_or_default()];
    file.read_exact_at(&mut tail, from)?;
    match tail.windows(4).rposition(|w| w == b"PK\x05\x06") {
        Some(at) => file.set_len((from + at as u64 + END_RECORD).min(size)),
        None => Ok(()),
    }
}

/// `bsdtar`, to write the archive on its input out as a ZIP whose files aren't compressed.
fn command(archive: File) -> Command {
    let mut command = Command::new(PROGRAM);
    command
        .args(["-c", "-f", "-", "--format", "zip"])
        .args(["--options", "zip:compression=store", "@-"])
        .env_clear()
        // Names in an archive can be in any script.
        .env("LC_ALL", "C.UTF-8")
        .current_dir("/")
        .stdin(archive)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: between fork and exec it only makes system calls that read what they're given.
    unsafe {
        command.pre_exec(|| {
            let limits = [
                (libc::RLIMIT_AS, MOST_MEMORY),
                (libc::RLIMIT_CPU, CPU_SECONDS),
                (libc::RLIMIT_CORE, 0),
                // No file it opens can be written to; pipes aren't files.
                (libc::RLIMIT_FSIZE, 0),
            ];
            for (what, most) in limits {
                let limit = libc::rlimit {
                    rlim_cur: most,
                    rlim_max: most,
                };
                if libc::setrlimit(what, &raw const limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command
}

/// A new empty file, whose name is taken away at once.
fn nameless() -> std::io::Result<File> {
    static NTH: AtomicU64 = AtomicU64::new(0);
    let folder = FOLDER.get().cloned().unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&folder)?;
    let nth = NTH.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!(".unpacking-{}-{nth}", std::process::id()));
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
