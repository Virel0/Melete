//! What a file is, told by what's in it rather than by its name: a release can carry a film's
//! name and hold a program, an archive or a web page. Only the first part of a file is read,
//! and what it says is compared with what its name says. This isn't an antivirus: it tells a
//! file that isn't what its name says, not whether a file is safe. Nothing is sent anywhere.
//!
//! What isn't recognised isn't called wrong: some real media starts with anything (a raw MP3, a
//! transport stream cut mid-packet), and whether a video plays is ffprobe's to say.

use std::io::Read;
use std::path::Path;

/// How much of a file's start says what it is.
const HEAD: u64 = 4 << 10;
/// How much of a text subtitle is read for its first line or its first time: a long comment or
/// styles may come before.
const TEXT_HEAD: u64 = 256 << 10;
/// The largest a subtitle written as text may be: styled ones carry their fonts with them.
const MOST_TEXT: u64 = 64 << 20;
/// The largest a subtitle drawn as pictures may be.
const MOST_PICTURES: u64 = 512 << 20;
/// A text subtitle smaller than this may hold no line at all: it's empty, not something else.
const HARDLY_ANYTHING: usize = 1 << 10;

const VIDEO: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "mts", "mov", "wmv", "webm", "mpg", "mpeg", "vob",
];
const AUDIO: &[&str] = &[
    "flac", "mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "aif", "aiff", "wv", "ape",
    "mpc", "wma", "ec3", "eac3", "ac3", "thd", "mlp", "mka", "dts",
];
const PICTURES: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "jxl"];
const TEXT_SUBTITLES: &[&str] = &["srt", "ass", "ssa", "vtt"];
const DRAWN_SUBTITLES: &[&str] = &["sub", "idx", "sup"];
/// Books and comics kept as an archive.
const ARCHIVED: &[&str] = &["epub", "cbz", "cbr", "cb7"];

/// Names of programs, shortcuts and scripts, by what each kind is called.
const RISKY: &[(&str, &[&str])] = &[
    (
        "a program",
        &[
            "exe", "com", "scr", "pif", "msi", "msix", "appx", "cpl", "dll", "jar", "apk", "app",
            "dmg", "pkg", "deb", "rpm", "appimage", "run", "gadget",
        ],
    ),
    ("a shortcut", &["lnk", "desktop", "scf", "library-ms"]),
    (
        "a script",
        &[
            "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "sh",
            "reg", "py", "command",
        ],
    ),
];
/// A note some old releases carry under a program's name, a hundred bytes of nothing.
const NOT_A_PROGRAM: &str = "rarbg_do_not_mirror.exe";
/// Whether it's the menu of a disc kept whole, which is written in Java and only its player runs.
pub(crate) fn not_a_risk(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".jar") && lower.split('/').any(|folder| folder == "bdmv")
}

/// What a file's first bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Is {
    Program,
    Shortcut,
    Script,
    /// An installer, or a document with macros: both are kept the same way.
    Compound,
    Archive,
    WebPage,
    Pdf,
    Picture,
    /// Video, audio, or drawn subtitles: which of them is ffprobe's to say.
    Media,
}

impl Is {
    fn said(self) -> &'static str {
        match self {
            Is::Program => "a program",
            Is::Shortcut => "a shortcut",
            Is::Script => "a script",
            Is::Compound => "an installer or an office document",
            Is::Archive => "an archive",
            Is::WebPage => "a web page",
            Is::Pdf => "a PDF",
            Is::Picture => "a picture",
            Is::Media => "a video or a sound file",
        }
    }

    /// Whether opening it could run something.
    fn runs(self) -> bool {
        matches!(
            self,
            Is::Program | Is::Shortcut | Is::Script | Is::Compound | Is::Archive
        )
    }
}

/// What's wrong with a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Wrong {
    /// Why, in plain words, naming the file: "Film.mkv is a program, not a video".
    pub(crate) why: String,
    /// Whether it holds something that could be run, or hides it: a program, a shortcut, a
    /// script, an installer or an archive.
    pub(crate) risky: bool,
}

/// What `head`, a file's first bytes, says it is; None when they don't say.
pub(crate) fn recognise(head: &[u8]) -> Option<Is> {
    const STARTS: &[(&[u8], Is)] = &[
        (b"\x7fELF", Is::Program),
        (b"\xfe\xed\xfa\xce", Is::Program),
        (b"\xfe\xed\xfa\xcf", Is::Program),
        (b"\xce\xfa\xed\xfe", Is::Program),
        (b"\xcf\xfa\xed\xfe", Is::Program),
        (b"\xca\xfe\xba\xbe", Is::Program),
        (b"dex\n03", Is::Program),
        (b"\x4c\0\0\0\x01\x14\x02\0", Is::Shortcut),
        (b"[InternetShortcut]", Is::Shortcut),
        (b"[Desktop Entry]", Is::Shortcut),
        (b"#!", Is::Script),
        (b"<?php", Is::Script),
        (b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", Is::Compound),
        (b"PK\x03\x04", Is::Archive),
        (b"PK\x05\x06", Is::Archive),
        (b"Rar!\x1a\x07", Is::Archive),
        (b"7z\xbc\xaf\x27\x1c", Is::Archive),
        (b"\x1f\x8b\x08", Is::Archive),
        (b"\xfd7zXZ\0", Is::Archive),
        (b"\x28\xb5\x2f\xfd", Is::Archive),
        (b"BZh", Is::Archive),
        (b"MSCF\0\0\0\0", Is::Archive),
        (b"%PDF-", Is::Pdf),
        (b"\xff\xd8\xff", Is::Picture),
        (b"\x89PNG\r\n\x1a\n", Is::Picture),
        (b"GIF87a", Is::Picture),
        (b"GIF89a", Is::Picture),
        (b"\xff\x0a", Is::Picture),
        (b"\0\0\0\x0cJXL \r\n\x87\n", Is::Picture),
        (b"\x1a\x45\xdf\xa3", Is::Media),
        (b"\x30\x26\xb2\x75\x8e\x66\xcf\x11", Is::Media),
        (b"\0\0\x01\xba", Is::Media),
        (b"OggS", Is::Media),
        (b"fLaC", Is::Media),
        (b"ID3", Is::Media),
        (b"wvpk", Is::Media),
        (b"MAC ", Is::Media),
        (b"FORM", Is::Media),
    ];
    if windows_program(head) {
        return Some(Is::Program);
    }
    if let Some((_, is)) = STARTS.iter().find(|(start, _)| head.starts_with(start)) {
        return Some(*is);
    }
    // A box's length, then its kind: MP4 and the pictures kept the same way.
    if head.get(4..8) == Some(b"ftyp") {
        return Some(match head.get(8..12) {
            Some(b"avif" | b"avis" | b"heic" | b"heix" | b"mif1") => Is::Picture,
            _ => Is::Media,
        });
    }
    if head.starts_with(b"RIFF") {
        return match head.get(8..12) {
            Some(b"WEBP") => Some(Is::Picture),
            Some(_) => Some(Is::Media),
            None => None,
        };
    }
    text_kind(head)
}

/// A Windows program: "MZ", and where it says its real header is, one. The letters alone could
/// start any text.
fn windows_program(head: &[u8]) -> bool {
    if !head.starts_with(b"MZ") {
        return false;
    }
    let Some(at) = head.get(0x3c..0x40) else {
        return false;
    };
    let at = u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize;
    // Past what was read: nothing but a program says such a thing after those letters and
    // the zeros a program has there.
    match head.get(at..at.saturating_add(4)) {
        Some(header) => header == b"PE\0\0" || header.starts_with(b"NE"),
        None => head.contains(&0) && head.len() as u64 >= HEAD,
    }
}

/// A web page or a script, by how its text starts.
fn text_kind(head: &[u8]) -> Option<Is> {
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let start = head.trim_ascii_start();
    let start = start[..start.len().min(64)].to_ascii_lowercase();
    if start.starts_with(b"<!doctype html") || start.starts_with(b"<html") {
        return Some(Is::WebPage);
    }
    if start.starts_with(b"@echo off") || start.starts_with(b"<script") {
        return Some(Is::Script);
    }
    None
}

/// What a file of this name should hold, and how that's said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Video,
    Audio,
    Picture,
    TextSubtitle,
    DrawnSubtitle,
    ArchivedBook,
    Pdf,
}

impl Named {
    fn by(name: &str) -> Option<Self> {
        let extension = extension(name)?;
        let of = |list: &[&str]| list.contains(&extension.as_str());
        Some(match () {
            () if of(VIDEO) => Named::Video,
            () if of(AUDIO) => Named::Audio,
            () if of(PICTURES) => Named::Picture,
            () if of(TEXT_SUBTITLES) => Named::TextSubtitle,
            () if of(DRAWN_SUBTITLES) => Named::DrawnSubtitle,
            () if of(ARCHIVED) => Named::ArchivedBook,
            () if extension == "pdf" => Named::Pdf,
            () => return None,
        })
    }

    fn said(self) -> &'static str {
        match self {
            Named::Video => "a video",
            Named::Audio => "a sound file",
            Named::Picture => "a picture",
            Named::TextSubtitle | Named::DrawnSubtitle => "subtitles",
            Named::ArchivedBook => "a book",
            Named::Pdf => "a PDF",
        }
    }

    fn may_be(self, is: Is) -> bool {
        match self {
            Named::Video | Named::Audio | Named::DrawnSubtitle => is == Is::Media,
            Named::Picture => is == Is::Picture,
            Named::TextSubtitle => false,
            Named::ArchivedBook => is == Is::Archive,
            Named::Pdf => is == Is::Pdf,
        }
    }
}

fn extension(name: &str) -> Option<String> {
    Some(Path::new(name).extension()?.to_str()?.to_lowercase())
}

/// What's wrong with the file at `path`, which is named `name` in the library (a part file's
/// own name says nothing); None when it can be what its name says.
///
/// # Errors
///
/// When it can't be read, which says nothing about the file.
pub(crate) fn wrong(name: &str, path: &Path) -> std::io::Result<Option<Wrong>> {
    let Some(named) = Named::by(name) else {
        return Ok(None);
    };
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut head = Vec::new();
    let wanted = match named {
        Named::TextSubtitle => TEXT_HEAD,
        _ => HEAD,
    };
    file.take(wanted).read_to_end(&mut head)?;
    if let Some(is) = recognise(&head)
        && !named.may_be(is)
    {
        return Ok(Some(Wrong {
            why: format!("{name} is {}, not {}", is.said(), named.said()),
            risky: is.runs(),
        }));
    }
    let most = match named {
        Named::TextSubtitle => MOST_TEXT,
        Named::DrawnSubtitle => MOST_PICTURES,
        _ => return Ok(None),
    };
    let harmless = |why: String| Some(Wrong { why, risky: false });
    if size > most {
        return Ok(harmless(format!(
            "{name} is {} MB, far more than subtitles are",
            size >> 20
        )));
    }
    if named == Named::TextSubtitle && !timed_text(&head) {
        return Ok(harmless(format!(
            "{name} holds no timed lines, so it isn't subtitles"
        )));
    }
    Ok(None)
}

/// Whether `head`, the start of a text subtitle, is timed text: SubRip's or WebVTT's times, a
/// styled subtitle's header or lines, or MicroDVD's frame numbers, whichever its name says, as
/// players read them by what's in them. One with hardly anything in it passes.
fn timed_text(head: &[u8]) -> bool {
    // UTF-16 writes a zero beside each plain letter.
    let wide = head.starts_with(b"\xff\xfe") || head.starts_with(b"\xfe\xff");
    let text: Vec<u8> = if wide {
        head.iter().copied().filter(|b| *b != 0).collect()
    } else {
        head.to_vec()
    };
    let lower = text.to_ascii_lowercase();
    let has = |part: &[u8]| lower.windows(part.len()).any(|w| w == part);
    if has(b"-->") || has(b"[script info]") || has(b"dialogue:") || has(b"webvtt") {
        return true;
    }
    let frames = lower
        .split(|b| *b == b'\n')
        .any(|line| line.starts_with(b"{") && line.windows(2).any(|w| w == b"}{"));
    frames || (text.len() < HARDLY_ANYTHING && !text.contains(&0))
}

/// Whether the file at `path`, of `size` bytes, is a program, a shortcut or a script by its name,
/// said as one ("a program").
pub(crate) fn risk(path: &str, size: i64) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if (name.eq_ignore_ascii_case(NOT_A_PROGRAM) && size < 1024) || not_a_risk(path) {
        return None;
    }
    let extension = extension(name)?;
    RISKY
        .iter()
        .find(|(_, list)| list.contains(&extension.as_str()))
        .map(|(kind, _)| *kind)
}

/// The programs, shortcuts and scripts among a download's files (`paths` with their sizes), as
/// said to an admin; None when it holds none. A web link, an `.nfo`, a `.txt` and samples are
/// ordinary: Melete never fetches them, and they run nothing.
pub(crate) fn risky_beside<'a>(paths: impl Iterator<Item = (&'a str, i64)>) -> Option<String> {
    let mut found: Vec<(&str, &str)> = Vec::new();
    for (path, size) in paths {
        if let Some(kind) = risk(path, size) {
            found.push((path.rsplit('/').next().unwrap_or(path), kind));
        }
    }
    let (first, kind) = found.first()?;
    Some(match found.len() {
        1 => format!("it holds {kind}, {first}, which a film, music or a book never needs"),
        n => format!(
            "it holds {n} programs, shortcuts or scripts ({first} is {kind}), which a film, music or a book never needs"
        ),
    })
}

#[cfg(test)]
mod tests;
