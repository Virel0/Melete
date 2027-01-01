//! Scanning a books, comics or audiobooks library: each EPUB, PDF or comic archive, each folder
//! of images in a comics library, and each audiobook (see [`audio`]) is an edition, with what
//! its own file says about it (or, when it says nothing, what its path says). Editions are
//! grouped into works, shared across libraries, so an ebook and its audiobook can be one work.
//! Files are read again only when new, changed, or read by an older reader. Nothing on disk is
//! ever written.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read as _;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::Context;
use sqlx::{SqliteConnection, SqlitePool};

use super::extensions::has_extension;
use super::scan::{FoundFile, Media, ScanReport, unix_seconds};
use super::{Library, LibraryKind};
use crate::books::comicinfo::{self, ComicInfo};
use crate::books::naming::{self, Number};
use crate::books::{Direction, Role, contents, epub, unpacked};
use crate::search_keys::fold;

pub(crate) mod audio;
mod comics;
mod save;
pub(crate) use audio::{AUDIOBOOK_EXTENSIONS, set_ffprobe};
use comics::{comic_archive, comic_folder};
use save::store;

/// What a comic archive says about itself, or else its name does, for one that isn't in a library
/// (yet).
pub(crate) struct ComicSays {
    pub(crate) title: String,
    pub(crate) series: Option<String>,
    /// Its volume, or its chapter as "c12".
    pub(crate) number: Option<Number>,
}

/// Opens the comic archive at `path`, called `name`, as a scan would: every page must be an image it can read.
pub(crate) fn comic_says(path: &Path, name: &str) -> anyhow::Result<ComicSays> {
    let mut read = comic_archive(path)?;
    let named = naming::comic(name, false);
    let number = comic_number(&mut read, named.number, named.chapter, named.volume);
    Ok(ComicSays {
        title: read.title,
        series: read.series.or(named.series),
        number,
    })
}

/// Ebooks a books library adopts.
pub(crate) const BOOK_EXTENSIONS: &[&str] = &["epub", "pdf", "mobi", "azw3", "azw"];
/// Comics a comics library adopts, besides folders of images.
pub(crate) const COMIC_EXTENSIONS: &[&str] = &["cbz", "cbr", "cb7", "pdf"];
/// Images that are a comic's pages.
pub(crate) const PAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "jxl"];
/// Which reading of files rows have: raised when the reader learns something, so files read
/// before are read again.
const READ_VERSION: i64 = 7;
/// Why a CBR or CB7 isn't read where nothing unpacks it: looked at again at each scan.
const NO_UNPACKER: &str =
    "CBR and CB7 comics are read with bsdtar (libarchive), which isn't installed";
/// Files read at once; the library usually sits on a network share.
const READERS: usize = 4;
/// Bytes of a page read for its size: its header, in every format but a JPEG with a large
/// thumbnail first. Read whole (to [`MOST_PAGE_BYTES`]) when that isn't enough.
const HEAD_BYTES: u64 = 256 << 10;

/// The largest page image read or served.
pub(crate) const MOST_PAGE_BYTES: u64 = 64 << 20;

/// The most pixels a page may have: a page larger than this isn't drawn, so a comic holding one
/// isn't served.
pub(crate) const MOST_PIXELS: u64 = 100_000_000;

/// Fewest images that make a folder a comic.
const FEWEST_PAGES: usize = 2;

/// One edition found by the walk.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    rel_path: String,
    format: Format,
    size: i64,
    modified: i64,
    /// An audiobook folder's files in order, by path in it, with their sizes.
    parts: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Epub,
    Pdf,
    Cbz,
    Cbr,
    Cb7,
    Images,
    Mobi,
    Azw3,
    M4b,
    M4a,
    Mp3,
    Ogg,
    Opus,
    Flac,
    /// A folder of audio files, an audiobook's parts.
    Audio,
}

impl Format {
    fn as_str(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Cbz => "cbz",
            Self::Cbr => "cbr",
            Self::Cb7 => "cb7",
            Self::Images => "images",
            Self::Mobi => "mobi",
            Self::Azw3 => "azw3",
            Self::M4b => "m4b",
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Flac => "flac",
            Self::Audio => "audio",
        }
    }

    fn of(name: &str) -> Option<Self> {
        let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match extension.as_str() {
            "epub" => Self::Epub,
            "pdf" => Self::Pdf,
            "cbz" => Self::Cbz,
            "cbr" => Self::Cbr,
            "cb7" => Self::Cb7,
            "mobi" => Self::Mobi,
            "azw3" | "azw" => Self::Azw3,
            _ => return None,
        })
    }

    /// Why a file of this format isn't read, for the ones that aren't.
    fn not_read(self) -> Option<&'static str> {
        match self {
            Self::Mobi | Self::Azw3 => {
                Some("MOBI and AZW3 books aren't read; converted to EPUB, it would be")
            }
            _ => None,
        }
    }
}

/// A comic's page as found: its image's name in the archive or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Page {
    name: String,
    kind: Option<String>,
    double: bool,
    chapter: Option<String>,
    width: u32,
    height: u32,
}

/// What one edition says about itself, from its file or else its path.
#[derive(Debug, Clone, Default, PartialEq)]
struct Read {
    title: String,
    credits: Vec<(Role, String)>,
    series: Option<String>,
    /// Its number in its series; a comic's one chapter's is written "c12", apart from volume 12.
    number: Option<Number>,
    /// The volume a comic's own details say, beside its number.
    volume: Option<Number>,
    language: Option<String>,
    isbn: Option<String>,
    publisher: Option<String>,
    published: Option<String>,
    description: Option<String>,
    subjects: Vec<String>,
    direction: Option<Direction>,
    age_rating: Option<i64>,
    pages: Option<Vec<Page>>,
    /// A book's chapters.
    chapters: Option<Vec<contents::Chapter>>,
    /// An audiobook's parts and chapters.
    audio: Option<audio::Listening>,
    cover: Option<String>,
    drm: bool,
    error: Option<String>,
}

/// Scans a books or comics library: walks it, reads the new and changed files, and saves it
/// all in one go.
///
/// # Errors
///
/// When the library's folder can't be walked or the database can't be written. A file that
/// can't be read isn't an error: it's saved with the reason, named from its path.
pub async fn scan(pool: &SqlitePool, library: &Library) -> anyhow::Result<ScanReport> {
    let progress = super::progress::Progress::start(pool, library.id, true).await;
    let scanned = scan_noting(pool, library, &progress).await;
    progress.finish().await;
    scanned
}

async fn scan_noting(
    pool: &SqlitePool,
    library: &Library,
    progress: &super::progress::Progress,
) -> anyhow::Result<ScanReport> {
    let (root, kind) = (library.path.clone(), library.kind);
    let media = match kind {
        LibraryKind::Comics => Media::Comics,
        LibraryKind::Audiobooks => Media::Audiobooks,
        _ => Media::Books,
    };
    let folders = progress.folders();
    let apart = super::walk::within(pool, library).await?;
    let walk = tokio::task::spawn_blocking(move || {
        super::walk::walk_from(&root, &apart, media, None, &folders)
    });
    let walked = progress
        .walking(
            super::progress::TICK,
            super::health::unless_down(&library.path, walk),
        )
        .await??
        .with_context(|| format!("scanning {}", library.path.display()))?;
    super::odd::note_strays(pool, library.id, walked.strays).await;
    let found = if kind == LibraryKind::Audiobooks {
        audio::editions(walked.found)
    } else {
        editions(walked.found)
    };
    let known: HashMap<String, (i64, i64)> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT rel_path, size, modified_at FROM book_editions
         WHERE library_id = ? AND read_version >= ? AND read_error IS NOT ?",
    )
    .bind(library.id)
    .bind(READ_VERSION)
    .bind(NO_UNPACKER)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(path, size, modified)| (path, (size, modified)))
    .collect();
    let stale: Vec<Found> = found
        .iter()
        .filter(|f| known.get(&f.rel_path) != Some(&(f.size, f.modified)))
        .cloned()
        .collect();
    let root = library.path.clone();
    let read = if kind == LibraryKind::Audiobooks {
        super::health::unless_down(&library.path, audio::read_all(root, stale)).await??
    } else {
        super::health::unless_down(
            &library.path,
            tokio::task::spawn_blocking(move || read_all(&root, kind, stale)),
        )
        .await??
    };
    let report = store(
        pool,
        library,
        &found,
        read,
        (walked.skipped, &walked.ignored),
    )
    .await?;
    if kind != LibraryKind::Comics {
        crate::books::series::regroup_noting(pool).await;
    }
    Ok(report)
}

/// The editions among the files a walk found: each book or comic file, and each folder holding
/// at least [`FEWEST_PAGES`] images and no book or comic file of its own, stamped with the size
/// and time of its images and its ComicInfo.xml.
fn editions(files: Vec<FoundFile>) -> Vec<Found> {
    let mut found = Vec::new();
    let mut folders: BTreeMap<String, (usize, i64, i64)> = BTreeMap::new();
    let mut holding_books: HashSet<String> = HashSet::new();
    for file in files {
        let folder = file
            .rel_path
            .rsplit_once('/')
            .map_or(String::new(), |(f, _)| f.to_owned());
        let name = file.rel_path.rsplit('/').next().unwrap_or_default();
        if name.eq_ignore_ascii_case("ComicInfo.xml") {
            // Not a page, but part of its folder's stamp: a changed ComicInfo (a raised age
            // rating) is read again.
            let entry = folders.entry(folder).or_default();
            entry.1 += file.size;
            entry.2 = entry.2.max(file.modified);
        } else if has_extension(&file.rel_path, PAGE_EXTENSIONS) {
            let entry = folders.entry(folder).or_default();
            entry.0 += 1;
            entry.1 += file.size;
            entry.2 = entry.2.max(file.modified);
        } else if let Some(format) = Format::of(&file.rel_path) {
            holding_books.insert(folder);
            found.push(Found {
                rel_path: file.rel_path,
                format,
                size: file.size,
                modified: file.modified,
                parts: Vec::new(),
            });
        }
    }
    for (folder, (images, size, modified)) in folders {
        if !folder.is_empty() && images >= FEWEST_PAGES && !holding_books.contains(&folder) {
            found.push(Found {
                rel_path: folder,
                format: Format::Images,
                size,
                modified,
                parts: Vec::new(),
            });
        }
    }
    found.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    found
}

/// Reads each file in `stale`, [`READERS`] at a time; one whose reading failed this once is
/// left out, to be read again at the next scan.
fn read_all(root: &Path, kind: LibraryKind, stale: Vec<Found>) -> HashMap<String, Read> {
    let queue = Mutex::new(stale);
    let read = Mutex::new(HashMap::new());
    std::thread::scope(|scope| {
        for _ in 0..READERS {
            scope.spawn(|| {
                loop {
                    let Some(found) = queue.lock().ok().and_then(|mut q| q.pop()) else {
                        return;
                    };
                    let Some(one) = read_one(root, kind, &found) else {
                        continue;
                    };
                    if let Ok(mut read) = read.lock() {
                        read.insert(found.rel_path, one);
                    }
                }
            });
        }
    });
    read.into_inner().unwrap_or_default()
}

/// What one edition says, from its file where it can be read, else from its path; None when
/// reading it failed this once (a PDF whose reader ran out of time, no room to unpack a CBR).
fn read_one(root: &Path, kind: LibraryKind, found: &Found) -> Option<Read> {
    let path = root.join(&found.rel_path);
    let mut read = match found.format {
        Format::Epub => match epub::read(&path) {
            Ok(epub) if epub.drm => from_epub(epub),
            Ok(epub) => with_chapters(from_epub(epub), &path),
            Err(err) => failed(&err),
        },
        Format::Cbr | Format::Cb7 if !unpacked::can_read() => Read {
            error: Some(NO_UNPACKER.to_owned()),
            ..Read::default()
        },
        Format::Cbz | Format::Cbr | Format::Cb7 => match comic_archive(&path) {
            Ok(read) => read,
            Err(err) if unpacked::not_now(&err) => {
                tracing::warn!(
                    rel_path = found.rel_path,
                    "couldn't unpack a comic: {err:#}"
                );
                return None;
            }
            Err(err) => failed(&err),
        },
        Format::Images => match comic_folder(&path) {
            Ok(read) => read,
            Err(err) => failed(&err),
        },
        Format::Pdf => match crate::books::pdf::renderer() {
            Some(renderer) => comics::pdf(renderer, &path)?,
            // Only where nothing draws PDFs (tests): listed, unread.
            None => Read::default(),
        },
        format => Read {
            error: format.not_read().map(str::to_owned),
            ..Read::default()
        },
    };
    named_from_path(&mut read, kind, found);
    Some(read)
}

fn failed(err: &anyhow::Error) -> Read {
    Read {
        error: Some(format!("{err:#}")),
        ..Read::default()
    }
}

fn from_epub(epub: epub::Epub) -> Read {
    Read {
        title: epub.title.unwrap_or_default(),
        credits: epub.creators,
        series: epub.series,
        number: epub.series_number,
        language: epub.language,
        isbn: epub.isbn,
        publisher: epub.publisher,
        published: epub.published,
        description: epub.description,
        subjects: epub.subjects,
        direction: epub.direction,
        cover: epub.cover,
        drm: epub.drm,
        ..Read::default()
    }
}

/// `read` with the book's chapters, or with why they can't be read: a book with no text to
/// read isn't served.
fn with_chapters(mut read: Read, path: &Path) -> Read {
    match contents::open(path)
        .and_then(|(mut archive, layout)| contents::chapters(&mut archive, &layout))
    {
        Ok(chapters) if chapters.is_empty() => {
            read.error = Some("it holds no text that can be read".to_owned());
        }
        Ok(chapters) => read.chapters = Some(chapters),
        Err(err) => read.error = Some(format!("{err:#}")),
    }
    read
}

/// A comic's number, from its own details and what its name says. A name that says it's one
/// chapter is believed, as is one that says a volume its details give too: a manga volume's
/// Number is often its first chapter's.
fn comic_number(
    read: &mut Read,
    named: Option<Number>,
    chapter: bool,
    volume: bool,
) -> Option<Number> {
    let (number, inside) = (read.number.take(), read.volume.take());
    match named {
        Some(n) if chapter => Some(Number {
            text: format!("c{}", n.text),
            value: n.value,
        }),
        Some(n) if volume && inside.as_ref().is_some_and(|v| v.value == n.value) => Some(n),
        named => number.or(inside).or(named),
    }
}

/// Fills in what the file didn't say from its path.
fn named_from_path(read: &mut Read, kind: LibraryKind, found: &Found) {
    if kind == LibraryKind::Comics {
        let name = naming::comic(&found.rel_path, found.format == Format::Images);
        read.series = read.series.take().or(name.series);
        read.number = comic_number(read, name.number, name.chapter, name.volume);
        if read.published.is_none() {
            read.published = name.year.map(|y| y.to_string());
        }
        if read.title.is_empty() {
            read.title = name.title;
        }
    } else {
        // A folder of parts is named as a book's folder is, not as a file.
        let name = if found.format == Format::Audio {
            naming::book(&format!("{}/_", found.rel_path))
        } else {
            naming::book(&found.rel_path)
        };
        // An audiobook's folders don't name its series: its work may be an ebook's in a
        // library some can't see, whose folder names mustn't reach the book they can.
        if read.series.is_none() && kind != LibraryKind::Audiobooks {
            (read.series, read.number) = (name.series, name.number);
        }
        if read.title.is_empty() {
            read.title = name.title;
        }
        if !read.credits.iter().any(|(role, _)| *role == Role::Author)
            && let Some(author) = name.author
        {
            read.credits.insert(0, (Role::Author, author));
        }
    }
}

#[cfg(test)]
mod tests;
