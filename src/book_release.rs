//! Reading a book, audiobook or comic release name: its format (EPUB, PDF, CBZ, M4B…), the
//! language it says, a comic's volume or volumes, whether it's chapters rather than volumes,
//! whether an audiobook says it's abridged, and whether a comic says it's coloured. A name that
//! says nothing about its format has none: an ebook's is never guessed, as guessing is how a
//! MOBI gets taken for an EPUB.

use std::sync::LazyLock;

use regex::Regex;

use crate::books::naming::{self, Number};

mod better;
mod chapters;
mod light_novels;
mod named;
mod pick;
mod rules;
mod seen;
mod wanted;
pub use better::*;
pub use chapters::*;
pub use light_novels::nyaa_query;
pub(crate) use light_novels::title_words;
pub use named::*;
pub use pick::*;
pub use rules::*;
pub use seen::*;
pub use wanted::*;

/// Formats a name can say, by kind. MOBI and AZW3 are read so they can be refused by name:
/// they're never taken.
pub const FORMATS: &[(&str, &[&str])] = &[
    ("EPUB", &["epub"]),
    ("PDF", &["pdf"]),
    ("MOBI", &["mobi", "prc"]),
    ("AZW3", &["azw3", "azw", "kf8", "kfx"]),
    ("CBZ", &["cbz"]),
    ("CBR", &["cbr"]),
    ("CB7", &["cb7"]),
    ("M4B", &["m4b"]),
    ("MP3", &["mp3"]),
    ("M4A", &["m4a", "aac"]),
    ("FLAC", &["flac"]),
];

/// Formats never taken, whatever a ranking says.
pub const NEVER: [&str; 2] = ["MOBI", "AZW3"];

/// Language words release names use, with the code each stands for.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("en", &["english", "eng"]),
    ("fr", &["french", "francais", "fre", "fra", "vf"]),
    ("de", &["german", "deutsch", "ger", "deu"]),
    ("es", &["spanish", "espanol", "spa", "esp"]),
    ("it", &["italian", "italiano", "ita"]),
    ("pt", &["portuguese", "portugues", "por"]),
    ("nl", &["dutch", "nederlands", "nld"]),
    ("pl", &["polish", "polski", "pol"]),
    ("ru", &["russian", "rus"]),
    ("ja", &["japanese", "jpn", "jap", "raw"]),
    ("zh", &["chinese", "chi", "zho"]),
    ("ko", &["korean", "kor"]),
];

/// What a release name says.
#[derive(Debug, Clone, PartialEq)]
pub struct BookRelease {
    /// One of [`FORMATS`]' names; None when it says none, or more than one.
    pub format: Option<&'static str>,
    /// A language code; None when it says none, or more than one.
    pub language: Option<&'static str>,
    /// A comic's volumes, first and last (the same for one).
    pub volumes: Option<(Number, Number)>,
    /// Whether it names chapters ("c001", "Chapter 5") and no whole volume.
    pub chapters: bool,
    /// Its chapters when it names some, first and last (the same for one).
    pub held: Option<(Number, Number)>,
    /// Whether it says it's abridged; "unabridged" isn't.
    pub abridged: bool,
    /// Whether it says it's coloured.
    pub coloured: bool,
}

/// The words of a name, lower case, split on anything but letters, digits and dots between
/// digits ("v10.5" stays one word).
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let decimal = c == '.'
            && word.chars().last().is_some_and(|p| p.is_ascii_digit())
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || decimal {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The one thing of `table` the words name, when they name exactly one.
fn the_one(words: &[String], table: &[(&'static str, &[&str])]) -> Option<&'static str> {
    let mut named: Vec<&'static str> = table
        .iter()
        .filter(|(_, names)| words.iter().any(|w| names.contains(&w.as_str())))
        .map(|(name, _)| *name)
        .collect();
    named.dedup();
    (named.len() == 1).then(|| named[0])
}

/// A volume, or a range of them, with its marker: "v01", "Vol. 3", "v01-v12", "Vol 1-10",
/// "Volumes 1 to 3", "Tome 2".
static VOLUMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])(?:volumes?|vols?\.?|tome|v|t)\s*(\d{1,4}(?:\.\d)?)(?:\s*(?:-|~|to)\s*(?:volumes?|vols?\.?|v|t)?\s*(\d{1,4}(?:\.\d)?))?(?:[^0-9]|$)",
    )
    .expect("a valid pattern")
});

/// A chapter, or a range of them, with its marker: "c012", "Ch. 3", "Chapters 1 to 3".
static CHAPTERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])(?:chapters?|chap\.?|ch\.?|c)\s*(\d{1,4}(?:\.\d)?)(?:\s*(?:-|~|to)\s*(?:chapters?|chap\.?|ch\.?|c)?\s*(\d{1,4}(?:\.\d)?))?(?:[^0-9]|$)",
    )
    .expect("a valid pattern")
});

/// The numbers `pattern` finds in `name`, first and last (the same for one).
fn numbered(pattern: &Regex, name: &str) -> Option<(Number, Number)> {
    let found = pattern.captures(name)?;
    let first = Number::parse(&found[1])?;
    let last = found.get(2).and_then(|l| Number::parse(l.as_str()));
    Some(match last {
        Some(last) if last.value > first.value => (first, last),
        _ => (first.clone(), first),
    })
}

/// Reads what `name` says.
pub fn parse(name: &str) -> BookRelease {
    let words = words(name);
    let chapters = words.iter().enumerate().any(|(i, w)| {
        w == "chapter"
            || w == "chapters"
            || (w == "ch" && words.get(i + 1).is_some_and(|n| Number::parse(n).is_some()))
            || (w.len() > 1 && w.starts_with('c') && w[1..].bytes().all(|b| b.is_ascii_digit()))
    });
    // "Vol.3 Ch.12" is the chapter, not volume 3; "v03 c012-020" is the volume.
    let volumes = numbered(&VOLUMES, name).filter(|_| !naming::comic(name, true).chapter);
    BookRelease {
        format: the_one(&words, FORMATS),
        language: the_one(&words, LANGUAGES),
        chapters: chapters && volumes.is_none(),
        held: numbered(&CHAPTERS, name).filter(|_| chapters && volumes.is_none()),
        volumes,
        abridged: words.iter().any(|w| w == "abridged"),
        coloured: crate::books::colour::says_coloured(name),
    }
}

#[cfg(test)]
mod tests;
