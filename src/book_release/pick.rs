//! Deciding on a book, audiobook or comic release by its name, as album releases are decided
//! on: whether it's what's wanted (the author and then the title, or the series and then a
//! wanted volume), in a format the admins' ranking takes, in the language wanted, unabridged,
//! and for a manga in the colour wanted; and picking the best of those accepted.
//!
//! Colour: asked for in colour, a release must say it's coloured, unless the admins allow
//! black and white when no coloured one is found (it then ranks below every coloured one);
//! asked for in black and white, a release that says it's coloured is refused; either takes
//! whichever ranks best. MOBI and AZW3 are never taken.
//!
//! Format: an ebook's name must say its format, so a MOBI is never taken for an EPUB. An
//! audiobook's or comic's often says none; it's taken, ranked below every one that says a
//! format taken, and its files are checked when it's imported.

use serde::Serialize;

use super::{Better, BookRelease, Chapters, NEVER, Rules, parse};
use crate::books::naming::Number;
use crate::search::comparable;

/// Words that may follow a book's title in a release name without making it another book:
/// editions, and what audiobook names add, as well as formats and languages.
const AFTER_TITLE: &[&str] = &[
    "retail",
    "ebook",
    "audiobook",
    "unabridged",
    "abridged",
    "edition",
    "illustrated",
    "annotated",
    "anniversary",
    "deluxe",
    "by",
    "read",
    "narrated",
    "v",
    "vol",
    "volume",
    "tome",
    "digital",
    "colored",
    "coloured",
    "full",
    "color",
    "colour",
];

/// Whether `word` may follow a title without making it another book.
pub(super) fn after_title(word: &str) -> bool {
    AFTER_TITLE.contains(&word)
        || super::FORMATS
            .iter()
            .chain(super::LANGUAGES)
            .any(|(_, names)| names.contains(&word))
}

/// Whether `word` names a volume or a chapter: "v", "vol", "v01", "c001", "ch", "chapter".
fn volume_or_chapter(word: &str) -> bool {
    let numbered = |marker: char| {
        word.len() > 1 && word.starts_with(marker) && word[1..].bytes().all(|b| b.is_ascii_digit())
    };
    [
        "v", "vol", "vols", "volume", "volumes", "tome", "t", "ch", "chapter", "chapters",
    ]
    .contains(&word)
        || ['v', 't', 'c'].into_iter().any(numbered)
}

/// Which of a comic's volumes are wanted, and which a library has.
#[derive(Debug, Clone, PartialEq)]
pub enum Wants {
    /// Every volume.
    All,
    /// Volumes from this one on, and those listed.
    From(f64, Vec<f64>),
    /// Only those listed.
    Listed(Vec<f64>),
}

/// What a wanted book or comic asks of a release.
#[derive(Debug, Clone)]
pub struct Wanted {
    /// book, audiobook or comic.
    pub kind: String,
    /// The book's title, or the comic's series.
    pub title: String,
    /// A book's or audiobook's author.
    pub author: Option<String>,
    /// A language code; None for any.
    pub language: Option<String>,
    /// A manga's colour: colour, black_and_white or either.
    pub colour: Option<String>,
    /// A comic's volumes wanted.
    pub wants: Wants,
    /// A comic's volumes in a library already.
    pub have: Vec<f64>,
    /// A comic's chapters wanted before a volume collects them; None for none.
    pub chapters: Option<Chapters>,
    /// What it may still be taken for though it's here, when books are upgraded.
    pub better: Better,
}

/// A release's decision.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decision {
    /// Whether it may be grabbed.
    pub accepted: bool,
    /// Its format, when its name says one.
    pub format: Option<&'static str>,
    /// The format's place in the ranking: higher is better; 0 for an audiobook or comic whose
    /// name says no format.
    pub rank: Option<i64>,
    /// Whether it says it's coloured.
    pub coloured: bool,
    /// A comic's wanted volumes it has that no library has yet; its chapters as "c20".
    pub volumes: Vec<String>,
    /// Why it was refused; empty when accepted.
    pub reasons: Vec<String>,
    /// Taken only because black and white is allowed for a manga wanted in colour.
    pub fallback: bool,
}

/// Whether `words` has `phrase` from `from` on: where it ends.
fn find(words: &[&str], phrase: &[&str], from: usize) -> Option<usize> {
    if phrase.is_empty() || words.len() < phrase.len() {
        return None;
    }
    (from..=words.len() - phrase.len())
        .find(|&i| words[i..i + phrase.len()] == *phrase)
        .map(|i| i + phrase.len())
}

/// Why `name` isn't the book `title` by `author`, or None when it is: every word of the
/// author's name, and the title with nothing around it that makes it another book: before it
/// only the start, the author, a series number or a word such as "ebook" ("Children of Dune"
/// isn't Dune), and after it nothing that goes on with another title ("Dune Messiah").
fn not_the_book(name: &str, title: &str, author: &str) -> Option<String> {
    let name = comparable(name);
    let words: Vec<&str> = name.split(' ').collect();
    let author_c = comparable(author);
    if !author_c.split(' ').all(|w| words.contains(&w)) {
        return Some(format!("it doesn't name the author ({author})"));
    }
    let title_c = comparable(title);
    let title_words: Vec<&str> = title_c.split(' ').collect();
    let neutral = |word: &str| {
        after_title(word)
            || author_c.split(' ').any(|a| a == word)
            || word.bytes().all(|b| b.is_ascii_digit())
    };
    let mut from = 0;
    while let Some(end) = find(&words, &title_words, from) {
        let start = end - title_words.len();
        if start.checked_sub(1).is_some_and(|i| !neutral(words[i])) {
            from = start + 1;
            continue;
        }
        match words.get(end) {
            None => return None,
            Some(next) if after_title(next) || author_c.split(' ').any(|a| a == *next) => {
                return None;
            }
            Some(next) if next.len() == 4 && next.bytes().all(|b| b.is_ascii_digit()) => {
                return None;
            }
            Some(_) => from = end - title_words.len() + 1,
        }
    }
    Some(format!("it doesn't name the book ({title}) on its own"))
}

/// Why `name` isn't the wanted book by `author`: [`not_the_book`], unless it's an ebook's name that
/// says it's a light novel, which goes by its title and volume.
fn not_wanted_book(name: &str, wanted: &Wanted, author: &str) -> Option<String> {
    if wanted.kind == "book" && super::light_novels::is_it(name, &wanted.title, author) {
        return None;
    }
    not_the_book(name, &wanted.title, author)
}

/// Why `name` isn't of the series `title`, or None when it is: the series' name, colour words
/// left out (a coloured edition's releases word them their own way), followed by its volume
/// (or chapter, refused later as such) or something that isn't another series' name.
pub(crate) fn not_the_series(name: &str, title: &str) -> Option<String> {
    let plain = crate::books::colour::without_colour_words(title);
    let name = comparable(&crate::books::colour::without_colour_words(name));
    let words: Vec<&str> = name.split(' ').collect();
    let series_c = comparable(&plain);
    let series: Vec<&str> = series_c.split(' ').collect();
    let mut from = 0;
    while let Some(end) = find(&words, &series, from) {
        let next = words.get(end).copied().unwrap_or_default();
        if next.is_empty() || volume_or_chapter(next) || after_title(next) {
            return None;
        }
        from = end - series.len() + 1;
    }
    Some(format!("it doesn't name the series ({title}) on its own"))
}

/// The wanted volumes from `first` to `last` that no library has.
pub(crate) fn wanted_volumes(wanted: &Wanted, first: &Number, last: &Number) -> Vec<String> {
    let inside = |v: f64| v >= first.value && v <= last.value && !wanted.have.contains(&v);
    let listed = |list: &[f64]| {
        list.iter()
            .copied()
            .filter(|v| inside(*v))
            .collect::<Vec<_>>()
    };
    let whole = |from: f64| {
        let start = first.value.max(from).ceil() as i64;
        let mut found: Vec<f64> = (start..=last.value.floor() as i64)
            .map(|v| v as f64)
            .filter(|v| inside(*v))
            .collect();
        // One volume that isn't whole ("10.5") is wanted with all of them.
        if first.value == last.value
            && first.value.fract() != 0.0
            && inside(first.value)
            && first.value >= from
        {
            found.push(first.value);
        }
        found
    };
    let mut found = match &wanted.wants {
        Wants::All => whole(0.0),
        Wants::From(from, list) => {
            let mut found = whole(*from);
            found.extend(listed(list));
            found
        }
        Wants::Listed(list) => listed(list),
    };
    found.sort_by(f64::total_cmp);
    found.dedup();
    found
        .into_iter()
        .map(|v| Number::parse(&v.to_string()).map_or_else(|| v.to_string(), |n| n.text))
        .collect()
}

/// The wanted chapters a release of chapters holds, or why it isn't taken.
fn wanted_chapters(wanted: &Wanted, release: &BookRelease) -> Result<Vec<String>, &'static str> {
    let Some(chapters) = &wanted.chapters else {
        return Err("it's chapters, and only volumes are taken");
    };
    let Some((first, last)) = &release.held else {
        return Err("it doesn't say which chapter");
    };
    let found = chapters.within(first, last);
    if found.is_empty() {
        return Err("it has no chapter that's wanted and not in the library");
    }
    Ok(found)
}

/// Whether release `name` names `wanted`: a book's author and title, or a comic's series, as
/// [`decide`] reads them; what an RSS release is checked against before it's decided on.
pub fn names(name: &str, wanted: &Wanted) -> bool {
    match (wanted.kind.as_str(), wanted.author.as_deref()) {
        ("comic", _) => not_the_series(name, &wanted.title).is_none(),
        (_, Some(author)) => not_wanted_book(name, wanted, author).is_none(),
        (_, None) => false,
    }
}

/// Why release `release` isn't in the language `wanted` asks for, or None when it is: the one
/// it names, or English when it names none, as names that say no language nearly always are.
pub(crate) fn other_language(wanted: &Wanted, release: &BookRelease) -> Option<String> {
    let want = wanted.language.as_deref()?;
    let base = crate::languages::Language::parse(want).map(|l| l.base);
    match release.language {
        Some(says) if base.as_deref() != Some(says) => {
            Some(format!("it's in another language ({says})"))
        }
        Some(_) => None,
        None if base.as_deref() != Some("en") => Some(format!(
            "it doesn't say it's in the language wanted ({want})"
        )),
        None => None,
    }
}

/// Decides on release `name` for `wanted` under `rules`.
pub fn decide(name: &str, wanted: &Wanted, rules: &Rules) -> Decision {
    let release: BookRelease = parse(name);
    let wanted = &*wanted.of_release(release.coloured);
    let mut reasons = Vec::new();
    let mut volumes = Vec::new();
    match (wanted.kind.as_str(), wanted.author.as_deref()) {
        ("comic", _) => {
            reasons.extend(not_the_series(name, &wanted.title));
            match &release.volumes {
                _ if release.chapters => {
                    volumes = wanted_chapters(wanted, &release).unwrap_or_else(|why| {
                        reasons.push(why.into());
                        Vec::new()
                    });
                }
                None => reasons.push("it doesn't say which volume".into()),
                Some((first, last)) => {
                    volumes = wanted_volumes(wanted, first, last);
                    if volumes.is_empty() {
                        reasons
                            .push("it has no volume that's wanted and not in the library".into());
                    }
                }
            }
        }
        (_, Some(author)) => reasons.extend(not_wanted_book(name, wanted, author)),
        (_, None) => reasons.push("a book is checked against its author".into()),
    }
    let ranking = rules.ranking(&wanted.kind);
    let rank = match release.format {
        Some(format) => ranking
            .iter()
            .position(|f| f == format)
            .map(|i| (ranking.len() - i) as i64),
        None => Some(0),
    };
    match release.format {
        Some(format) if NEVER.contains(&format) => reasons.push(format!("{format} is never taken")),
        Some(format) if rank.is_none() => {
            reasons.push(format!("{format} isn't a format taken for this"));
        }
        Some(format) if wanted.better.above.is_some_and(|above| rank <= Some(above)) => {
            reasons.push(format!(
                "the library has it in a format as good as {format} already"
            ));
        }
        Some(_) => {}
        None if wanted.kind == "book" => reasons.push("it doesn't say its format".into()),
        None => {}
    }
    reasons.extend(other_language(wanted, &release));
    if wanted.kind == "audiobook" && release.abridged {
        reasons.push("it's abridged".into());
    }
    let mut fallback = false;
    match (wanted.colour.as_deref(), release.coloured) {
        (Some("colour"), false) if rules.colour_fallback => fallback = true,
        (Some("colour"), false) => {
            reasons.push("it isn't coloured, and the manga is wanted in colour".into())
        }
        (Some("black_and_white"), true) => {
            reasons.push("it's coloured, and the manga is wanted in black and white".into());
        }
        _ => {}
    }
    Decision {
        accepted: reasons.is_empty(),
        format: release.format,
        rank,
        coloured: release.coloured,
        volumes,
        reasons,
        fallback,
    }
}
