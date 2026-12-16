//! The models folder's files, checked against the [`catalogue`](super::catalogue): a file is
//! ready only when its size and SHA-256 are the catalogue's. A file is read whole and checked
//! before a model is made from those same bytes, so what's loaded is what was checked.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::catalogue::{File, Model};

/// How a file in the models folder stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not in the folder.
    Missing,
    /// There, but it can't be read (its permissions, say).
    Unreadable,
    /// Not the catalogue's size: another version, or a download cut short.
    WrongSize,
    /// The catalogue's size, but other bytes: another file of the same size, or damaged.
    WrongChecksum,
    /// The catalogue's file.
    Ready,
}

/// The state of every file of `model` in `folder`, in the catalogue's order. A file whose
/// size and time are unchanged since it was last checked isn't read again.
pub fn check(folder: &Path, model: &Model) -> Vec<(File, State)> {
    model
        .files
        .iter()
        .map(|file| (*file, check_file(folder, file)))
        .collect()
}

/// The state of a model in `folder`: ready when every file is, else its first file's that
/// isn't.
pub fn model_state(files: &[(File, State)]) -> State {
    files
        .iter()
        .map(|(_, state)| *state)
        .find(|state| *state != State::Ready)
        .unwrap_or(State::Ready)
}

/// A check made: the file's size and time then, and its state.
type Checked = (u64, SystemTime, State);

/// Checks already made, by path.
static CHECKED: LazyLock<Mutex<HashMap<PathBuf, Checked>>> = LazyLock::new(Mutex::default);

/// The state of `file` in `folder`, read again only when its size or time changed.
pub fn check_file(folder: &Path, file: &File) -> State {
    let path = folder.join(file.name);
    let meta = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return State::Missing,
        Err(err) if err.kind() == ErrorKind::NotFound => return State::Missing,
        Err(_) => return State::Unreadable,
    };
    if meta.len() != file.bytes {
        return State::WrongSize;
    }
    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let known = CHECKED
        .lock()
        .ok()
        .and_then(|checked| checked.get(&path).copied());
    if let Some((bytes, time, state)) = known
        && bytes == meta.len()
        && time == modified
    {
        return state;
    }
    let state = match hashed(&path, file) {
        Ok(()) => State::Ready,
        Err(state) => state,
    };
    if let Ok(mut checked) = CHECKED.lock() {
        checked.insert(path, (meta.len(), modified, state));
    }
    state
}

/// The bytes of `file` in `folder`, when they're the catalogue's.
///
/// # Errors
///
/// The file's [`State`] when it isn't ready.
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "only the local AI loads models")
)]
pub fn read_checked(folder: &Path, file: &File) -> Result<Vec<u8>, State> {
    let bytes = match std::fs::read(folder.join(file.name)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(State::Missing),
        Err(_) => return Err(State::Unreadable),
    };
    if bytes.len() as u64 != file.bytes {
        return Err(State::WrongSize);
    }
    if !matches_sha256(&bytes, file.sha256) {
        return Err(State::WrongChecksum);
    }
    Ok(bytes)
}

/// Checks that `path` holds `file`, by reading it a piece at a time, so checking a model of a
/// few GB doesn't hold it all in memory.
///
/// # Errors
///
/// The file's [`State`] when it isn't `file`.
pub fn hashed(path: &Path, file: &File) -> Result<(), State> {
    let mut opened = match std::fs::File::open(path) {
        Ok(opened) => opened,
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(State::Missing),
        Err(_) => return Err(State::Unreadable),
    };
    let mut hasher = Sha256::new();
    let mut piece = vec![0_u8; 1 << 20];
    let mut read: u64 = 0;
    loop {
        match std::io::Read::read(&mut opened, &mut piece) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(piece.get(..n).unwrap_or_default());
                read += n as u64;
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(State::Unreadable),
        }
    }
    if read != file.bytes {
        return Err(State::WrongSize);
    }
    if hex(&hasher.finalize()) != file.sha256 {
        return Err(State::WrongChecksum);
    }
    Ok(())
}

/// `digest` in lower-case hex.
fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `bytes` have the SHA-256 `hex`, in lower-case hex.
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "only the local AI loads models")
)]
fn matches_sha256(bytes: &[u8], hex: &str) -> bool {
    self::hex(&Sha256::digest(bytes)) == hex
}
