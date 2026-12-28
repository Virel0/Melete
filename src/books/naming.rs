//! What a book's or comic's path says, for when its file says nothing: its series, number,
//! title and author from how people name folders (`Author/Title/`, `Author/Series/01 Title/`,
//! `Series/Volume 01.cbz`, `Series/Chapter 012/`). Also ISBNs, as ISBN-13, and the order names
//! sort in.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;

/// A number as written ("3", "10.5") and as a number for sorting.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    pub text: String,
    pub value: f64,
}

impl Number {
    /// `text` read as a number ("012" is 12, "10.5" stays), or None when it isn't one.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let value: f64 = text
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite() && *v >= 0.0)?;
        let (whole, part) = match text.split_once('.') {
            Some((whole, part)) => (whole, part.trim_end_matches('0')),
            None => (text, ""),
        };
        let whole = whole.trim_start_matches('0');
        let whole = if whole.is_empty() { "0" } else { whole };
        let text = if part.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{part}")
        };
        Some(Self { text, value })
    }
}

/// What a comic's path says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct ComicName {
    pub series: Option<String>,
    pub number: Option<Number>,
    /// Whether it's one chapter, and `number` the chapter's.
    pub chapter: bool,
    /// Whether it's a volume with nothing numbered after it ("Series v03"), so `number` can only
    /// be the volume's. "Series v1 012" may be the 12th issue of a first run.
    pub volume: bool,
    /// The name without its number and tags, for a title.
    pub title: String,
    pub year: Option<i64>,
}

/// What a book's path says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct BookName {
    pub author: Option<String>,
    pub series: Option<String>,
    pub number: Option<Number>,
    pub title: String,
}

static BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\{[^}]*\}|\([^)]*\)").expect("valid"));
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(((?:19|20)\d\d)\)").expect("valid"));
/// A number after a marker: v01, Vol. 2, Volume 3, c012, Ch. 4, Chapter 5, #06, T07, Tome 8.
static MARKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?P<before>.*?)[\s._-]*(?:\b(?P<marker>v|vol\.?|volume|c|ch\.?|chap\.?|chapter|t|tome|book)|#)\s*(?P<number>\d+(?:\.\d+)?)\b",
    )
    .expect("valid")
});
/// The chapter after a volume, "Vol.3 Ch.12"; with `last`, the chapters the volume holds.
static CHAPTER_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^[\s._,-]*(?:c|ch\.?|chap\.?|chapter)\s*(?P<number>\d+(?:\.\d+)?)\b(?P<last>\s*(?:-|~|to)\s*(?:c|ch\.?)?\s*\d)?",
    )
    .expect("valid")
});
/// A number at the end of a name: "Series 012", "Series - 12.5".
static TRAILING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<before>.*?)[\s._-]+(?P<number>\d+(?:\.\d+)?)\s*$").expect("valid")
});
/// A number at the start of a name: "01 Title", "2. Title", "03 - Title".
static LEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<number>\d+(?:\.\d+)?)(?:[\s._-]+|\.\s*)(?P<after>.+)$").expect("valid")
});

/// A name with underscores as spaces and runs of space made one.
fn tidy(name: &str) -> String {
    name.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == '.' || c == ',' || c.is_whitespace())
        .to_owned()
}

/// The last part of a path without its extension (none for a folder).
fn stem(rel_path: &str, folder: bool) -> &str {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    if folder {
        return name;
    }
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// The folders a path is in, from the library's top.
fn folders(rel_path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = rel_path.split('/').collect();
    parts.pop();
    parts
}

/// What a comic's path says: `folder` when the comic is a folder of images.
pub fn comic(rel_path: &str, folder: bool) -> ComicName {
    let raw = stem(rel_path, folder);
    let year = YEAR.captures(raw).and_then(|c| c[1].parse::<i64>().ok());
    let bare = tidy(&BRACKETS.replace_all(raw, " "));
    let (before, number) = match MARKED.captures(&bare).or_else(|| TRAILING.captures(&bare)) {
        Some(c) => (tidy(&c["before"]), Number::parse(&c["number"])),
        None => (bare.clone(), None),
    };
    let (chapter, volume) = marked_as(&bare);
    let number = chapter.clone().or(number);
    let parent = folders(rel_path)
        .last()
        .map(|f| tidy(&BRACKETS.replace_all(f, " ")));
    // "Series/Volume 01.cbz" names its series by the folder; "Series v01.cbz" by itself.
    let series = match (before.is_empty(), parent) {
        (false, _) => Some(before),
        (true, Some(parent)) if !parent.is_empty() => Some(parent),
        _ => None,
    };
    ComicName {
        title: if bare.is_empty() {
            raw.to_owned()
        } else {
            bare
        },
        series,
        number,
        chapter: chapter.is_some(),
        volume,
        year,
    }
}

/// The one chapter a comic's name says it is, if it is one, and whether it's a volume with
/// nothing numbered after it.
fn marked_as(name: &str) -> (Option<Number>, bool) {
    let Some(marked) = MARKED.captures(name) else {
        return (None, false);
    };
    let Some(marker) = marked.name("marker") else {
        return (None, false);
    };
    if marker.as_str().to_ascii_lowercase().starts_with('c') {
        return (Number::parse(&marked["number"]), false);
    }
    let after = &name[marked.get(0).map_or(name.len(), |m| m.end())..];
    let chapter = CHAPTER_AFTER
        .captures(after)
        .filter(|c| c.name("last").is_none())
        .and_then(|c| Number::parse(&c["number"]));
    (chapter, !after.contains(|c: char| c.is_ascii_digit()))
}

/// What a book's path says: `Author/Title.epub`, `Author/Title/…`, or
/// `Author/Series/01 Title/…`.
pub fn book(rel_path: &str) -> BookName {
    let folders = folders(rel_path);
    let file = tidy(&BRACKETS.replace_all(stem(rel_path, false), " "));
    let author = folders.first().map(|a| tidy(a)).filter(|a| !a.is_empty());
    let (series, number, title) = match folders.as_slice() {
        [] | [_] => (None, None, file),
        [_, title] => (None, None, tidy(title)),
        [_, series, .., last] => match LEADING.captures(last) {
            Some(c) => (
                Some(tidy(series)),
                Number::parse(&c["number"]),
                tidy(&c["after"]),
            ),
            None => (None, None, tidy(last)),
        },
    };
    BookName {
        author,
        series,
        number,
        title,
    }
}

/// Compares names as people count: "2" before "10", case set aside.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits
                };
                let (x, y) = (take(&mut a), take(&mut b));
                let (tx, ty) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// An identifier read as an ISBN, as ISBN-13: `urn:isbn:978…`, `isbn:…`, with or without
/// hyphens, ISBN-10 made 13. None when its check digit is wrong or it isn't one.
pub fn isbn13(identifier: &str) -> Option<String> {
    let lower = identifier.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("urn:isbn:")
        .or_else(|| lower.strip_prefix("isbn:"))
        .or_else(|| lower.strip_prefix("isbn"))
        .unwrap_or(&lower);
    if rest
        .chars()
        .any(|c| !(c.is_ascii_digit() || matches!(c, '-' | ' ' | 'x')))
    {
        return None;
    }
    let digits: Vec<char> = rest.chars().filter(|c| *c != '-' && *c != ' ').collect();
    match digits.len() {
        13 if digits.iter().all(char::is_ascii_digit) => {
            let d: Vec<u32> = digits.iter().filter_map(|c| c.to_digit(10)).collect();
            let sum: u32 = d
                .iter()
                .enumerate()
                .map(|(i, v)| if i % 2 == 0 { *v } else { v * 3 })
                .sum();
            (sum.is_multiple_of(10) && (rest.starts_with("978") || rest.starts_with("979")))
                .then(|| digits.iter().collect())
        }
        10 if digits[..9].iter().all(char::is_ascii_digit) => {
            let check = match digits[9] {
                'x' => 10,
                c => c.to_digit(10)?,
            };
            let d: Vec<u32> = digits[..9].iter().filter_map(|c| c.to_digit(10)).collect();
            let sum: u32 = d
                .iter()
                .enumerate()
                .map(|(i, v)| v * (10 - i as u32))
                .sum::<u32>()
                + check;
            if !sum.is_multiple_of(11) {
                return None;
            }
            let body: String = std::iter::once("978".to_owned())
                .chain(d.iter().map(u32::to_string))
                .collect();
            let sum: u32 = body
                .chars()
                .filter_map(|c| c.to_digit(10))
                .enumerate()
                .map(|(i, v)| if i % 2 == 0 { v } else { v * 3 })
                .sum();
            Some(format!("{body}{}", (10 - sum % 10) % 10))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(text: &str) -> Option<Number> {
        Number::parse(text)
    }

    #[test]
    fn comics_are_named_by_series_and_number() {
        let named = |p: &str, folder: bool| {
            let c = comic(p, folder);
            (c.series, c.number.map(|n| n.text), c.year)
        };
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(
            named(
                "Blue Lock/Blue Lock v04 (2021) (Digital) (Group).cbz",
                false
            ),
            (some("Blue Lock"), some("4"), Some(2021))
        );
        assert_eq!(
            named("Berserk/Volume 01.cbz", false),
            (some("Berserk"), some("1"), None)
        );
        assert_eq!(
            named("Berserk/Chapter 012.5", true),
            (some("Berserk"), some("12.5"), None)
        );
        assert_eq!(
            named("One Piece - c1001 [Group].cbz", false),
            (some("One Piece"), some("1001"), None)
        );
        assert_eq!(
            named("Saga #012.cbz", false),
            (some("Saga"), some("12"), None)
        );
        assert_eq!(
            named("Saga/Saga 012.cbz", false),
            (some("Saga"), some("12"), None)
        );
        assert_eq!(
            named("Watchmen (1987).cbz", false),
            (some("Watchmen"), None, Some(1987))
        );
        assert_eq!(
            named("Akira/Akira Tome 3.cbz", false),
            (some("Akira"), some("3"), None)
        );
    }

    #[test]
    fn a_chapter_is_told_from_a_volume() {
        let says = |p: &str| {
            let c = comic(p, false);
            (c.number.map(|n| n.text), c.chapter, c.volume)
        };
        let n = |s: &str| Some(s.to_owned());
        for (path, said) in [
            ("One Piece - c1001 [Group].cbz", (n("1001"), true, false)),
            ("Berserk/Chapter 012.5.cbz", (n("12.5"), true, false)),
            ("Berserk/Vol.03 Ch.012.cbz", (n("12"), true, false)),
            ("Berserk/Volume 3 - Chapter 12.cbz", (n("12"), true, false)),
            // The chapters a volume holds don't make it a chapter.
            ("Berserk v03 (c012-020).cbz", (n("3"), false, true)),
            ("Berserk v03 c012-020.cbz", (n("3"), false, false)),
            ("Berserk/Volume 03 (2021).cbz", (n("3"), false, true)),
            // A run and its issue, and names that say neither.
            ("Saga v1 012.cbz", (n("1"), false, false)),
            ("Saga #012.cbz", (n("12"), false, false)),
            ("Saga/Saga 012.cbz", (n("12"), false, false)),
            ("Watchmen.cbz", (None, false, false)),
        ] {
            assert_eq!(says(path), said, "{path}");
        }
    }

    #[test]
    fn books_are_named_by_their_folders() {
        let named = |p: &str| {
            let b = book(p);
            (b.author, b.series, b.number.map(|n| n.text), b.title)
        };
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(named("Dune.epub"), (None, None, None, "Dune".into()));
        assert_eq!(
            named("Frank Herbert/Dune.epub"),
            (some("Frank Herbert"), None, None, "Dune".into())
        );
        assert_eq!(
            named("Frank Herbert/Dune/book.epub"),
            (some("Frank Herbert"), None, None, "Dune".into())
        );
        assert_eq!(
            named("Frank Herbert/Dune Saga/02 Dune Messiah/book.epub"),
            (
                some("Frank Herbert"),
                some("Dune Saga"),
                some("2"),
                "Dune Messiah".into()
            )
        );
    }

    #[test]
    fn numbers_keep_their_halves() {
        assert_eq!(n("012").unwrap().text, "12");
        assert_eq!(n("10.50").unwrap().text, "10.5");
        assert_eq!(n("0").unwrap().text, "0");
        assert_eq!(n("x"), None);
        assert_eq!(n("-1"), None);
    }

    #[test]
    fn names_sort_as_people_count() {
        let mut names = vec!["p10.jpg", "p2.jpg", "P1.jpg", "p02a.jpg", "a/p1.jpg"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            names,
            ["a/p1.jpg", "P1.jpg", "p2.jpg", "p02a.jpg", "p10.jpg"]
        );
    }

    #[test]
    fn reads_isbns() {
        assert_eq!(
            isbn13("urn:isbn:978-0-441-17271-9").as_deref(),
            Some("9780441172719")
        );
        assert_eq!(isbn13("0441172717").as_deref(), Some("9780441172719"));
        assert_eq!(
            isbn13("ISBN 0-8044-2957-X").as_deref(),
            Some("9780804429573")
        );
        assert_eq!(isbn13("9780441172718"), None);
        assert_eq!(isbn13("urn:uuid:1234"), None);
        assert_eq!(isbn13("1234567890123"), None);
    }
}
