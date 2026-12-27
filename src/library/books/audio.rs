//! Reading an audiobooks library. Each M4B is an audiobook of its own; other audio files make
//! one audiobook of the folder they're in, its parts in natural order, and a folder named as a
//! disc (`CD 1`, `Disc 2`, `Part 3`) holds parts of the folder above it. Several M4Bs in one
//! folder are one book in parts only when their names differ by numbers alone.
//!
//! ffprobe reads each part's length, chapters and tags, in a process of its own with a time
//! limit, as it does every other file. A book is named by its tags (album or title, album
//! artist or artist, narrator or composer), else by its path, and so joins the work of its
//! ebook when the author and title match. Nothing on disk is ever written.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, OnceLock};

use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::*;
use crate::books::contents::LONGEST_TITLE;
use crate::books::epub::{LONGEST_DESCRIPTION, MOST_SUBJECTS};
use crate::probe::{self, ProbeError, Tags};

/// Audio files an audiobooks library adopts.
pub(crate) const AUDIOBOOK_EXTENSIONS: &[&str] = &["m4b", "m4a", "mp3", "ogg", "opus", "flac"];
/// Most parts one audiobook may have, and most chapters.
const MOST_PARTS: usize = 5_000;
const MOST_CHAPTERS: usize = 5_000;
/// Longest a name, title, publisher or language tag is kept, in characters; an ebook's
/// limits ([`LONGEST_DESCRIPTION`], [`MOST_SUBJECTS`], [`LONGEST_TITLE`]) hold for the rest.
const LONGEST_NAME: usize = 500;
/// Most people one tag may credit.
const MOST_NAMES: usize = 50;
/// Longest a date tag is kept: `YYYY-MM-DD`.
const LONGEST_DATE: usize = 10;

/// A folder holding one disc's or part's files.
static DISC: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:cd|disc|disk|part)\s*[-_.]?\s*\d+$").expect("valid")
});
/// "(Unabridged)" and the like after a title, which the ebook's title hasn't.
static ABRIDGED: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)\s*[(\[](?:un)?abridged[)\]]\s*$").expect("valid"));

/// ffprobe, as configured; set once at start.
static FFPROBE: OnceLock<PathBuf> = OnceLock::new();

/// Notes the ffprobe that reads audiobooks; without it, the one on the `PATH` does.
pub(crate) fn set_ffprobe(path: PathBuf) {
    let _ = FFPROBE.set(path);
}

/// The ffprobe that reads audiobooks.
pub(crate) fn ffprobe() -> PathBuf {
    FFPROBE
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("ffprobe"))
}

/// One file of an audiobook, as read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Part {
    /// Its path in the edition's folder; empty when the edition is the file.
    pub(super) name: String,
    pub(super) size: i64,
    pub(super) duration: f64,
    pub(super) codec: Option<String>,
}

/// A chapter: its title, the part it's in, and where it starts there and how long it runs.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Chapter {
    pub(super) title: Option<String>,
    pub(super) part: usize,
    pub(super) start: f64,
    pub(super) duration: f64,
}

/// What listening to an audiobook needs: its parts and chapters.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Listening {
    pub(super) parts: Vec<Part>,
    pub(super) chapters: Vec<Chapter>,
}

impl Listening {
    /// Its length, all parts together.
    pub(super) fn duration(&self) -> f64 {
        self.parts.iter().map(|p| p.duration).sum()
    }
}

/// The format of an audio file, by its extension.
fn format_of(name: &str) -> Option<Format> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "m4b" => Format::M4b,
        "m4a" => Format::M4a,
        "mp3" => Format::Mp3,
        "ogg" => Format::Ogg,
        "opus" => Format::Opus,
        "flac" => Format::Flac,
        _ => return None,
    })
}

/// The audiobooks among the files a walk found: each file alone in its folder, each M4B among
/// differently named ones, and each folder of parts.
pub(super) fn editions(files: Vec<FoundFile>) -> Vec<Found> {
    let mut found = Vec::new();
    let mut folders: BTreeMap<String, Vec<(String, FoundFile)>> = BTreeMap::new();
    for file in files {
        let Some(format) = format_of(&file.rel_path) else {
            continue;
        };
        let Some((folder, name)) = file.rel_path.rsplit_once('/') else {
            // Loose at the top: a book of its own.
            found.push(alone(file, format));
            continue;
        };
        let (folder, name) = match folder.rsplit_once('/') {
            Some((above, disc)) if DISC.is_match(disc) => {
                (above.to_owned(), format!("{disc}/{name}"))
            }
            _ => (folder.to_owned(), name.to_owned()),
        };
        folders.entry(folder).or_default().push((name, file));
    }
    for (folder, mut files) in folders {
        let all_m4b = files
            .iter()
            .all(|(name, _)| format_of(name) == Some(Format::M4b));
        if files.len() == 1 || (all_m4b && !numbered_alike(&files)) {
            for (name, file) in files {
                let format = format_of(&name).unwrap_or(Format::Audio);
                found.push(alone(file, format));
            }
            continue;
        }
        files.sort_by(|a, b| naming::natural(&a.0, &b.0));
        found.push(Found {
            rel_path: folder,
            format: Format::Audio,
            size: files.iter().map(|(_, f)| f.size).sum(),
            modified: files.iter().map(|(_, f)| f.modified).max().unwrap_or(0),
            parts: files.into_iter().map(|(name, f)| (name, f.size)).collect(),
        });
    }
    found.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    found
}

fn alone(file: FoundFile, format: Format) -> Found {
    Found {
        rel_path: file.rel_path,
        format,
        size: file.size,
        modified: file.modified,
        parts: Vec::new(),
    }
}

/// Whether the names differ only by their numbers (`Book - Part 1.m4b`, `Book - Part 2.m4b`).
fn numbered_alike(files: &[(String, FoundFile)]) -> bool {
    let bare = |name: &str| fold(&name.replace(|c: char| c.is_ascii_digit(), ""));
    let first = bare(&files[0].0);
    files.iter().all(|(name, _)| bare(name) == first)
}

/// Reads each audiobook in `stale`, [`READERS`] at a time, named from its path where its tags
/// say nothing. A book ffprobe couldn't get to (a slow share) is left out, to be read next time.
///
/// # Errors
///
/// When ffprobe can't run at all.
pub(super) async fn read_all(
    root: PathBuf,
    stale: Vec<Found>,
) -> anyhow::Result<HashMap<String, Read>> {
    let ffprobe = Arc::new(
        FFPROBE
            .get()
            .cloned()
            .unwrap_or_else(|| PathBuf::from("ffprobe")),
    );
    let (root, gate) = (Arc::new(root), Arc::new(Semaphore::new(READERS)));
    let mut tasks = JoinSet::new();
    for found in stale {
        let (ffprobe, root, gate) = (ffprobe.clone(), root.clone(), gate.clone());
        tasks.spawn(async move {
            let _turn = gate.acquire_owned().await?;
            let read = read_one(&ffprobe, &root, &found).await?;
            anyhow::Ok((found, read))
        });
    }
    let mut read = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        let (found, one) = done??;
        if let Some(mut one) = one {
            named_from_path(&mut one, LibraryKind::Audiobooks, &found);
            read.insert(found.rel_path, one);
        }
    }
    Ok(read)
}

/// What one audiobook's parts say; `None` when ffprobe couldn't get to one of them.
async fn read_one(ffprobe: &Path, root: &Path, found: &Found) -> anyhow::Result<Option<Read>> {
    let parts = if found.parts.is_empty() {
        vec![(String::new(), found.size)]
    } else {
        found.parts.clone()
    };
    if parts.len() > MOST_PARTS {
        return Ok(Some(unread(format!("it has more than {MOST_PARTS} parts"))));
    }
    let mut listening = Listening::default();
    let mut tags: Option<Tags> = None;
    for (index, (name, size)) in parts.into_iter().enumerate() {
        let path = match name.as_str() {
            "" => root.join(&found.rel_path),
            name => root.join(&found.rel_path).join(name),
        };
        let (probed, own) = match probe::audiobook(ffprobe, &path, &path).await {
            Ok(done) => done,
            Err(ProbeError::Failed(why)) => return Ok(Some(unread(said(&name, &why)))),
            Err(err @ (ProbeError::TimedOut | ProbeError::Unreadable(_))) => {
                tracing::debug!(rel_path = found.rel_path, error = %err, "audiobook read later");
                return Ok(None);
            }
            Err(ProbeError::Unavailable(err)) => return Err(err),
        };
        let Some(audio) = probed.info.audio.first() else {
            return Ok(Some(unread(said(&name, "it holds no audio"))));
        };
        let Some(duration) = probed
            .info
            .duration_seconds
            .filter(|d| d.is_finite() && *d > 0.0)
        else {
            return Ok(Some(unread(said(&name, "ffprobe gave no length"))));
        };
        let before = listening.chapters.len();
        for c in probed.chapters.unwrap_or_default() {
            let end = c.end.min(duration);
            if c.start < end {
                listening.chapters.push(Chapter {
                    title: c.title.map(|t| short(&t, LONGEST_TITLE)),
                    part: index,
                    start: c.start,
                    duration: end - c.start,
                });
            }
        }
        if listening.chapters.len() == before {
            // A part without chapters is one: named by its title, else its file.
            let title = own.get("title").cloned().or_else(|| {
                let file = name.rsplit('/').next().unwrap_or(&name);
                (!file.is_empty())
                    .then(|| file.rsplit_once('.').map_or(file, |(s, _)| s).to_owned())
            });
            listening.chapters.push(Chapter {
                title: title.map(|t| short(&t, LONGEST_TITLE)),
                part: index,
                start: 0.0,
                duration,
            });
        }
        // Counted as they come, so a book of a million chapters is never held whole.
        if listening.chapters.len() > MOST_CHAPTERS {
            return Ok(Some(unread(format!(
                "it has more than {MOST_CHAPTERS} chapters"
            ))));
        }
        listening.parts.push(Part {
            name,
            size,
            duration,
            codec: Some(audio.codec.clone()).filter(|c| c != "unknown"),
        });
        tags.get_or_insert(own);
    }
    let mut read = from_tags(&tags.unwrap_or_default(), found.parts.is_empty());
    read.audio = Some(listening);
    Ok(Some(read))
}

fn unread(why: String) -> Read {
    Read {
        error: Some(why),
        ..Read::default()
    }
}

fn said(part: &str, why: &str) -> String {
    match part {
        "" => why.to_owned(),
        part => format!("{part}: {why}"),
    }
}

/// What an audiobook's tags (its first part's) say. A file's own title is the book's when it's
/// the whole book; a part's title is only its own.
fn from_tags(tags: &Tags, whole: bool) -> Read {
    let tag = |names: &[&str]| names.iter().find_map(|n| tags.get(*n)).cloned();
    let title = if whole {
        tag(&["album", "title"])
    } else {
        tag(&["album"])
    };
    let names = |value: Option<String>, most: usize| -> Vec<String> {
        value
            .iter()
            .flat_map(|v| v.split(';'))
            .map(|n| short(n, LONGEST_NAME))
            .filter(|n| !n.is_empty())
            .take(most)
            .collect()
    };
    let mut credits: Vec<(Role, String)> = names(tag(&["album_artist", "artist"]), MOST_NAMES)
        .into_iter()
        .map(|n| (Role::Author, n))
        .collect();
    credits.extend(
        names(tag(&["narrator", "composer"]), MOST_NAMES)
            .into_iter()
            .map(|n| (Role::Narrator, n)),
    );
    Read {
        title: title
            .map(|t| {
                ABRIDGED
                    .replace(&short(&t, LONGEST_NAME), "")
                    .trim()
                    .to_owned()
            })
            .unwrap_or_default(),
        credits,
        language: tag(&["language"]).map(|t| short(&t, LONGEST_NAME)),
        isbn: tag(&["isbn"]).as_deref().and_then(naming::isbn13),
        publisher: tag(&["publisher"]).map(|t| short(&t, LONGEST_NAME)),
        published: tag(&["date", "year"]).map(|t| short(&t, LONGEST_DATE)),
        description: tag(&["description", "synopsis", "comment"])
            .map(|t| short(&t, LONGEST_DESCRIPTION)),
        subjects: names(tag(&["genre"]), MOST_SUBJECTS),
        ..Read::default()
    }
}

/// `text`'s first `most` characters, trimmed.
fn short(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((end, _)) => text[..end].trim_end().to_owned(),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests;
