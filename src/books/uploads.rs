//! Adding a book or comic file someone has to a library, from the web UI or an app, in two
//! steps. The file is received into a private folder and opened there: it must be what its name
//! says, readable and without copy protection ([`look`]). What it says about itself is answered,
//! for whoever sent it to put right; only once they've said what it is and which library it goes
//! in is it placed there ([`adding`]), named as a download's is, never over a file that's there
//! nor when the library has it already. A file nobody finishes adding is deleted after an hour.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use futures_util::StreamExt;
use serde::Serialize;
use sqlx::SqlitePool;
use tokio::io::AsyncWriteExt;

use crate::auth::User;
use crate::books::unpacked;

mod adding;
mod look;

pub use adding::{Details, add};
pub use look::Seen;

/// The largest file taken.
pub const MOST_BYTES: u64 = 2 << 30;
/// The kinds of file taken, by their extensions; the last two only where [`formats`] says.
const FORMATS: [&str; 5] = ["epub", "pdf", "cbz", "cbr", "cb7"];
/// Files one person may have waiting at once, being received included.
const MOST_WAITING: usize = 5;
/// How long a file waits to be added.
const KEPT_FOR: Duration = Duration::from_secs(3600);
/// How long the sender may send nothing.
const QUIET_FOR: Duration = Duration::from_secs(60);
/// How often, in bytes received, the disk's room is looked at.
const LOOK_EVERY: u64 = 64 << 20;

/// Why a file isn't taken or added.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// This person may not add files.
    NotAllowed,
    /// Something about the file or what was said of it, in words.
    Invalid(String),
    /// Larger than [`MOST_BYTES`].
    TooLarge,
    /// Too many of this person's wait already.
    Busy,
    /// There's no room for it.
    Full,
    /// No file of this person's waits by that id.
    NotFound,
    /// It's in the library already, or its library can't take it now.
    Conflict(String),
}

/// The kinds of file taken here: CBR and CB7 only where something unpacks them.
pub fn formats() -> &'static [&'static str] {
    let all = if unpacked::can_read() { 5 } else { 3 };
    &FORMATS[..all]
}

/// The folder files are received into, under `data_dir`.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("book-uploads")
}

/// Whether `user` may add files: an admin always, anyone else once an admin says so.
pub async fn may_add(pool: &SqlitePool, user: &User) -> sqlx::Result<bool> {
    if user.is_admin {
        return Ok(true);
    }
    sqlx::query_scalar("SELECT may_add_books FROM users WHERE id = ?")
        .bind(user.id)
        .fetch_one(pool)
        .await
}

/// Someone who isn't an admin, and whether they may add files.
#[derive(Debug, PartialEq, Serialize, sqlx::FromRow)]
pub struct Person {
    /// The user's id.
    pub id: i64,
    /// Their username.
    pub username: String,
    /// Whether they may.
    pub allowed: bool,
}

/// Everyone who isn't an admin, by username.
pub async fn people(pool: &SqlitePool) -> sqlx::Result<Vec<Person>> {
    sqlx::query_as(
        "SELECT id, username, may_add_books AS allowed FROM users
         WHERE is_admin = 0 ORDER BY username",
    )
    .fetch_all(pool)
    .await
}

/// Lets user `id` add files, or stops them. False when there's no such user.
pub async fn allow(pool: &SqlitePool, id: i64, allowed: bool) -> sqlx::Result<bool> {
    let changed = sqlx::query("UPDATE users SET may_add_books = ? WHERE id = ?")
        .bind(allowed)
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(changed > 0)
}

/// A file received, or being so.
struct Waiting {
    user_id: i64,
    /// What it is, and when it had been received and looked at.
    seen: Option<(Seen, Instant)>,
    /// Whether it's being put in a library now.
    adding: bool,
}

/// The files waiting to be added. In memory only: a restart forgets them, and deletes what's
/// left of them on disk.
#[derive(Default)]
pub struct Uploads {
    waiting: Mutex<HashMap<String, Waiting>>,
}

/// A place taken in [`Uploads`] for a file, given up with the file when dropped unless kept: a
/// sender who goes away leaves nothing behind.
struct Place {
    uploads: Arc<Uploads>,
    id: String,
    path: PathBuf,
    kept: bool,
}

impl Drop for Place {
    fn drop(&mut self) {
        if !self.kept {
            self.uploads.lock().remove(&self.id);
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Uploads {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Waiting>> {
        self.waiting.lock().expect("no holder panics")
    }

    /// Takes a place for a file of `user_id`'s in `folder`.
    fn place(self: &Arc<Self>, user_id: i64, folder: &Path) -> anyhow::Result<Option<Place>> {
        let id = crate::auth::random_token("")?;
        let mut waiting = self.lock();
        if waiting.values().filter(|w| w.user_id == user_id).count() >= MOST_WAITING {
            return Ok(None);
        }
        let one = Waiting {
            user_id,
            seen: None,
            adding: false,
        };
        waiting.insert(id.clone(), one);
        Ok(Some(Place {
            uploads: self.clone(),
            path: folder.join(&id),
            id,
            kept: false,
        }))
    }

    /// Forgets the files nobody added in time, and deletes every file in `folder` that isn't
    /// waiting: those, and what a restart left.
    pub fn sweep(&self, folder: &Path) {
        self.sweep_at(folder, Instant::now());
    }

    fn sweep_at(&self, folder: &Path, now: Instant) {
        let mut waiting = self.lock();
        waiting.retain(|_, w| {
            w.adding
                || w.seen
                    .as_ref()
                    .is_none_or(|(_, at)| now.duration_since(*at) < KEPT_FOR)
        });
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !waiting.contains_key(name.to_string_lossy().as_ref()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Deletes a file of `user_id`'s that waits. False when none does by that id.
    pub fn drop_one(&self, folder: &Path, user_id: i64, id: &str) -> bool {
        let mut waiting = self.lock();
        if waiting
            .get(id)
            .is_none_or(|w| w.user_id != user_id || w.adding)
        {
            return false;
        }
        waiting.remove(id);
        let _ = std::fs::remove_file(folder.join(id));
        true
    }

    /// Takes the file `id` of `user_id`'s to add it, which only one request does at a time.
    fn claim(self: &Arc<Self>, folder: &Path, user_id: i64, id: &str) -> Option<Claim> {
        let mut waiting = self.lock();
        let one = waiting
            .get_mut(id)
            .filter(|w| w.user_id == user_id && !w.adding)?;
        let (seen, _) = one.seen.clone()?;
        one.adding = true;
        Some(Claim {
            uploads: self.clone(),
            path: folder.join(id),
            seen,
            added: false,
        })
    }
}

/// A file being put in a library: gone from [`Uploads`] once it's there, waiting again if it
/// couldn't be.
struct Claim {
    uploads: Arc<Uploads>,
    path: PathBuf,
    seen: Seen,
    added: bool,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut waiting = self.uploads.lock();
        if self.added {
            waiting.remove(&self.seen.id);
            let _ = std::fs::remove_file(&self.path);
        } else if let Some(one) = waiting.get_mut(&self.seen.id) {
            one.adding = false;
        }
    }
}

/// Receives a file named `name` from `user` into `folder`, and answers what it is.
pub async fn receive(
    pool: &SqlitePool,
    uploads: &Arc<Uploads>,
    folder: &Path,
    user: &User,
    (name, body): (&str, Body),
) -> anyhow::Result<Result<Seen, Refused>> {
    if !may_add(pool, user).await? {
        return Ok(Err(Refused::NotAllowed));
    }
    let format = match look::format_of(name) {
        Ok(format) => format,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    tokio::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .await?;
    uploads.sweep(folder);
    let Some(mut place) = uploads.place(user.id, folder)? else {
        return Ok(Err(Refused::Busy));
    };
    let size = match write(body, &place.path).await? {
        Ok(size) => size,
        Err(refused) => return Ok(Err(refused)),
    };
    let mut seen = match look::look(&place.path, name, format).await? {
        Ok(seen) => seen,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    (seen.id, seen.size) = (place.id.clone(), size);
    if let Some(one) = uploads.lock().get_mut(&place.id) {
        one.seen = Some((seen.clone(), Instant::now()));
    }
    place.kept = true;
    let (uploads, folder) = (uploads.clone(), folder.to_path_buf());
    tokio::spawn(async move {
        tokio::time::sleep(KEPT_FOR).await;
        let _ = tokio::task::spawn_blocking(move || uploads.sweep(&folder)).await;
    });
    Ok(Ok(seen))
}

/// Writes what arrives to `path`, as long as it isn't too large and leaves the disk some room.
async fn write(body: Body, path: &Path) -> anyhow::Result<Result<u64, Refused>> {
    let folder = path.parent().unwrap_or(path).to_path_buf();
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .await?;
    let mut stream = body.into_data_stream();
    let (mut size, mut looked) = (0u64, None);
    loop {
        let chunk = match tokio::time::timeout(QUIET_FOR, stream.next()).await {
            Ok(None) => break,
            Ok(Some(Ok(chunk))) => chunk,
            Ok(Some(Err(_))) | Err(_) => {
                return Ok(Err(Refused::Invalid("it stopped arriving".into())));
            }
        };
        size += chunk.len() as u64;
        if size > MOST_BYTES {
            return Ok(Err(Refused::TooLarge));
        }
        if looked != Some(size / LOOK_EVERY) {
            looked = Some(size / LOOK_EVERY);
            if crate::disk::space(&folder)?.nearly_full() {
                return Ok(Err(Refused::Full));
            }
        }
        file.write_all(&chunk).await?;
    }
    if size == 0 {
        return Ok(Err(Refused::Invalid("it's empty".into())));
    }
    file.flush().await?;
    file.sync_all().await?;
    Ok(Ok(size))
}

#[cfg(test)]
mod tests;
