//! What a file nothing uses is, by its name: what libraries ordinarily carry beside their media
//! (notes, artwork, lyrics, subtitles, a disc's own files, other programs' catalogues) is
//! expected, and isn't noted.

use super::Kind;
use crate::contents;

/// Kinds of files other programs and people keep beside media on purpose, and media itself, which
/// may sit in a library of another kind.
const EXPECTED: &[&str] = &[
    // Notes and catalogues.
    "nfo",
    "txt",
    "md",
    "url",
    "webloc",
    "website",
    "html",
    "htm",
    "rtf",
    "doc",
    "docx",
    "xml",
    "opf",
    "db",
    "json",
    "csv",
    "log",
    "ignore",
    "ini",
    "torrent",
    "nzb",
    // Checksums, cue sheets and playlists.
    "sfv",
    "md5",
    "sha1",
    "sha256",
    "crc",
    "ffp",
    "accurip",
    "cue",
    "toc",
    "m3u",
    "m3u8",
    "pls",
    // Lyrics, subtitles, fonts, chapters and seek-bar previews.
    "lrc",
    "srt",
    "ass",
    "ssa",
    "vtt",
    "sub",
    "idx",
    "sup",
    "smi",
    "ttf",
    "otf",
    "ttc",
    "edl",
    "chapters",
    "bif",
    // Pictures and booklets.
    "jpg",
    "jpeg",
    "png",
    "webp",
    "gif",
    "avif",
    "jxl",
    "bmp",
    "tif",
    "tiff",
    "tbn",
    "svg",
    "heic",
    "pdf",
    // Video and audio.
    "mkv",
    "mp4",
    "m4v",
    "avi",
    "ts",
    "m2ts",
    "mts",
    "mov",
    "wmv",
    "webm",
    "mpg",
    "mpeg",
    "vob",
    "ogm",
    "ogv",
    "flv",
    "divx",
    "rmvb",
    "3gp",
    "flac",
    "mp3",
    "m4a",
    "m4b",
    "aac",
    "ogg",
    "oga",
    "opus",
    "wav",
    "aif",
    "aiff",
    "wv",
    "ape",
    "mpc",
    "wma",
    "ec3",
    "eac3",
    "ac3",
    "thd",
    "mlp",
    "mka",
    "dts",
    "dsf",
    "dff",
    "tak",
    "tta",
    "alac",
    "mid",
    // Books and comics.
    "epub",
    "mobi",
    "azw",
    "azw3",
    "cbz",
    "cbr",
    "cb7",
    "cbt",
    "djvu",
    "fb2",
    // A DVD's or Blu-ray's own files, kept whole.
    "ifo",
    "bup",
    "bdmv",
    "mpls",
    "clpi",
    "bdjo",
    "crt",
    "sig",
    "properties",
];
/// Half a file, as download and copy tools name one.
const PARTIAL: &[&str] = &[
    "part",
    "partial",
    "!qb",
    "!ut",
    "bc!",
    "crdownload",
    "download",
    "aria2",
    "tmp",
    "temp",
    "incomplete",
    "filepart",
    "unfinished",
];
const ARCHIVES: &[&str] = &[
    "rar", "zip", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "par2",
];
/// Folders a file server or an operating system keeps for itself.
const THEIR_OWN: &[&str] = &[
    "@eadir",
    "#recycle",
    "$recycle.bin",
    "lost+found",
    "system volume information",
    "__macosx",
];

/// Whether a folder of this name is a file server's or an operating system's own, in which nothing
/// is noted.
pub(crate) fn set_apart(name: &str) -> bool {
    THEIR_OWN.contains(&name.to_lowercase().as_str())
}

/// What a file at `rel_path` that nothing uses is, and why it's noted; None for what libraries
/// ordinarily carry.
pub(crate) fn by_name(rel_path: &str, size: i64) -> Option<(Kind, String)> {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    if let Some(risk) = contents::risk(rel_path, size) {
        return Some((Kind::Runs, format!("{name} is {risk}")));
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_lowercase());
    let Some(extension) = extension.filter(|e| !e.is_empty()) else {
        return Some((
            Kind::Unknown,
            format!("{name} doesn't say what kind of file it is"),
        ));
    };
    let of = |list: &[&str]| list.contains(&extension.as_str());
    if of(EXPECTED) || contents::not_a_risk(rel_path) {
        return None;
    }
    if of(PARTIAL) {
        return Some((
            Kind::Leftover,
            format!("{name} is half a file: a download or a copy that didn't finish"),
        ));
    }
    if of(ARCHIVES) || archive_part(&extension) {
        return Some((
            Kind::Leftover,
            format!("{name} is an archive, which Melete doesn't open"),
        ));
    }
    Some((
        Kind::Unknown,
        format!("{name} is a kind of file Melete doesn't know (.{extension})"),
    ))
}

/// One part of an archive split in several: "film.r00", "film.001".
fn archive_part(extension: &str) -> bool {
    let digits = extension.strip_prefix(['r', 'z']).unwrap_or(extension);
    (2..=3).contains(&digits.len())
        && extension.len() == 3
        && digits.bytes().all(|b| b.is_ascii_digit())
}
