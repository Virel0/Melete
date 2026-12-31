//! What reads input from strangers (torrents, archives, books, subtitles, feeds, names), fed
//! with anything at all: it may refuse it, but never crash, hang, or let a path out of its
//! folder. Built only for tests, which try a few thousand changed inputs on every change, and
//! with `--features fuzzing`, which makes this binary a fuzzer (`docs/FUZZING.md`).

use std::io::Write as _;
use std::os::fd::AsRawFd as _;
use std::path::PathBuf;
use std::sync::Arc;

use crate::paths;

/// A reader: feeds it `data` and checks what comes out.
type Reader = fn(&[u8]);
/// What a reader's inputs are made from.
type Seeds = fn() -> Vec<Vec<u8>>;

/// Every reader fed, by the name `MELETE_FUZZ` gives it, with where its inputs start from.
const READERS: [(&str, Reader, Seeds); 11] = [
    ("torrent", torrent, seeds::torrents),
    ("release", release, seeds::names),
    ("feed", feed, seeds::feeds),
    ("subtitles", subtitles, seeds::subtitles),
    ("lyrics", lyrics, seeds::lyrics),
    ("archive", archive, seeds::archives),
    ("book", book, seeds::books),
    ("book-text", book_text, seeds::book_texts),
    ("nfo", nfo, seeds::nfos),
    ("playlist", playlist, seeds::playlists),
    ("proxy-header", proxy_header, seeds::proxy_headers),
];

fn text(data: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(data)
}

/// A `.torrent` file from an indexer. One accepted for streaming has the same hash read both ways.
fn torrent(data: &[u8]) {
    if let Some(hash) = crate::deluge::torrent_hash(data) {
        assert!(crate::deluge::is_hash(&hash));
        crate::media_source::verified::fed(data, &hash);
    }
}

/// A release's or file's name, from an indexer or a disk.
fn release(data: &[u8]) {
    let name = &*text(data);
    let read = crate::release::parse(name);
    let folder = crate::transfer::destination::folder_name(&read.title, Some(2001));
    assert!(paths::plain(&folder), "{folder:?}");
    crate::music_release::parse(name);
    crate::book_release::parse(name);
    crate::library::episode_in(name);
}

/// An indexer's answers, in each of the kinds read.
fn feed(data: &[u8]) {
    let answer = &*text(data);
    let _ = crate::torznab::parse_items(answer);
    let _ = crate::torznab::parse_caps(answer);
    let _ = crate::torznab::parse_apibay(answer);
    let _ = crate::torznab::parse_uindex(answer, 1_800_000_000);
    let _ = crate::torznab::parse_ebookbay(answer);
    let _ = crate::torznab::parse_archive(answer);
}

/// A subtitle file, and the fonts and script of a styled one.
fn subtitles(data: &[u8]) {
    let read = crate::subtitles::in_utf8(data.to_vec(), "A Film.ja.srt");
    drop(read);
    crate::subtitles::styled_ass(&text(data));
    crate::subtitles::typesets(&text(data));
    crate::styled_subtitles::ass::font_type(data);
    if let Ok(script) = crate::styled_subtitles::ass::read(data) {
        assert!(script.spoken().iter().all(|(start, _)| start.is_finite()));
        // Written back a little later, it still reads.
        let moved = script.shifted(|_| 1.5);
        if script.events.iter().all(|e| e.end < 3600.0) {
            assert!(crate::styled_subtitles::ass::read(moved.as_bytes()).is_ok());
        }
    }
}

fn lyrics(data: &[u8]) {
    if let Some(lyrics) = crate::lyrics::Lyrics::from_text(crate::lyrics::Source::File, &text(data))
    {
        for line in lyrics.lines() {
            assert!(line.start.is_none_or(|at| at.is_finite() && at >= 0.0));
        }
    }
}

/// `data` as a file with no name, and a path it can be opened by.
fn unnamed(data: &[u8]) -> (Arc<std::fs::File>, PathBuf) {
    let mut file = tempfile::tempfile().expect("a file");
    file.write_all(data).expect("room for it");
    let path = format!("/proc/self/fd/{}", file.as_raw_fd()).into();
    (Arc::new(file), path)
}

/// A ZIP: a comic, a book, a set of fonts.
fn archive(data: &[u8]) {
    let (file, _) = unnamed(data);
    let Ok(mut archive) = crate::books::archive::Archive::from_file(file) else {
        return;
    };
    let names: Vec<String> = archive.names().map(str::to_owned).collect();
    for name in names.iter().take(20) {
        assert!(paths::plain(name), "{name:?}");
        if let Ok(read) = archive.read(name, 1 << 20) {
            assert!(read.len() <= 1 << 20);
        }
    }
}

/// A whole EPUB.
fn book(data: &[u8]) {
    let (_file, path) = unnamed(data);
    if let Ok(book) = crate::books::epub::read(&path)
        && let Some(cover) = book.cover
    {
        assert!(paths::plain(&cover), "{cover:?}");
    }
}

/// The texts inside books and comics.
fn book_text(data: &[u8]) {
    let text = &*text(data);
    let _ = crate::books::comicinfo::parse(text);
    if let Ok(path) = crate::books::epub::package_path(text) {
        assert!(paths::plain(&path), "{path:?}");
    }
    if let Some(path) = crate::books::epub::resolve("OEBPS/text/one.xhtml", text) {
        assert!(paths::plain(&path), "{path:?}");
    }
}

fn nfo(data: &[u8]) {
    crate::library::parse_nfo(data);
}

/// A playlist someone brings along, as CSV or lines.
fn playlist(data: &[u8]) {
    let _ = crate::playlist_import::parse(&text(data));
}

/// What a proxy in front of Melete says of the client.
fn proxy_header(data: &[u8]) {
    let _ = crate::tls::proxy_header::v1(&text(data));
    if let Some((head, block)) = data.split_first_chunk() {
        let _ = crate::tls::proxy_header::v2(*head, block);
    }
}

/// Feeds `data` to the reader called `name`.
#[cfg(feature = "fuzzing")]
fn feed_to(name: &str, data: &[u8]) {
    let found = READERS.iter().find(|(reader, ..)| *reader == name);
    found.expect("MELETE_FUZZ names a reader").1(data);
}

#[cfg(feature = "fuzzing")]
mod fuzzer {
    use std::sync::LazyLock;

    /// The reader to feed.
    static READER: LazyLock<String> = LazyLock::new(|| {
        std::env::var("MELETE_FUZZ").unwrap_or_else(|_| {
            let names: Vec<&str> = super::READERS.iter().map(|(name, ..)| *name).collect();
            eprintln!("set MELETE_FUZZ to one of: {}", names.join(" "));
            std::process::exit(2)
        })
    });

    /// With `MELETE_FUZZ_SEEDS`, writes what the reader's inputs start from in that folder.
    fn seeds() {
        let Some(folder) = std::env::var_os("MELETE_FUZZ_SEEDS").map(std::path::PathBuf::from)
        else {
            return;
        };
        let reader = super::READERS.iter().find(|(name, ..)| *name == *READER);
        let seeds = reader.expect("MELETE_FUZZ names a reader").2();
        for (n, seed) in seeds.iter().enumerate() {
            std::fs::write(folder.join(format!("seed-{n}")), seed).expect("the folder is there");
        }
        std::process::exit(0);
    }

    libfuzzer_sys::fuzz_target!(init: seeds(), |data: &[u8]| super::feed_to(&READER, data));
}

mod seeds;

#[cfg(test)]
mod tests;
