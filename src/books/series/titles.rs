//! What books' titles alone say about the series they're in, with no service asked: a title that
//! says so ("The Well of Ascension (Mistborn, Book Two)", "Overlord, Vol. 3"), and titles by one
//! author that begin alike ("Harry Potter and the …", "Mistborn: …"). Only a series of two books
//! or more is one: a single title proves nothing.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::books::naming::Number;
use crate::search::comparable;
use crate::search_keys::fold;

/// A work as the library has it.
#[derive(Debug, Clone)]
pub struct Book {
    pub id: i64,
    pub title: String,
    pub author: String,
    /// The series it's known to be in, by its file or by Open Library.
    pub series: Option<String>,
}

/// A book's place in a series.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub series: String,
    pub number: Option<Number>,
}

/// A number with a word that marks it as a book's in a series.
const MARKED: &str = r"(?:#\s*|(?:book|volume|vol\.?|part|no\.?)\s*)(?P<n>\d{1,3}(?:\.\d{1,2})?|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)";

fn regex(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){}", pattern.replace("MARKED", MARKED))).expect("valid")
}

/// "Book 2 of the Mistborn Trilogy".
static NUMBER_OF: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^MARKED\s+(?:of|in)\s+(?P<series>.+)$"));
/// "Mistborn, 2" with a number sign, or "Mistborn Book Two".
static SERIES_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<series>.+?)[\s,:;–—-]+MARKED$"));
/// "Mistborn 2", between brackets only: a title may end in a number of its own.
static BARE_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<series>.+?),?\s+(?P<n>\d{1,2}(?:\.\d{1,2})?)$"));
/// "Book One", all that follows a series' name.
static ONLY_NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"^MARKED$"));
/// "Overlord, Vol. 3 (light novel)", "Mistborn Book 2: The Well of Ascension".
static SERIES_FIRST: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<series>.+?)[\s,:;–—-]+MARKED(?:\s*[:;,(\[–—-].*)?$"));
/// A title's last brackets.
static BRACKETED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<title>.+?)\s*[(\[](?P<inside>[^()\[\]]+)[)\]]\s*$"));
/// What comes before a colon or a dash, and what comes after.
static PARTED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<lead>.+?)(?:\s*:\s+|\s+[–—-]\s+)(?P<rest>.+)$"));
/// "Harry Potter and the Goblet of Fire", in a few languages.
static JOINED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<lead>.+?)\s+(?:and|&|und|et|y|e|en|og|och)\s+(?P<rest>.+)$"));
/// What says which edition a book is, and nothing about a series.
static EDITION: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?:(?:a|the)\s+)?(?:novel|novella|memoir|light novel|.*\bedition)$"));
/// What a series is called beside its name.
static KIND_OF_SERIES: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\s+(?:series|trilogy|saga|cycle|novels|books)$"));

/// The most words of a name before "and" that can be a series' ("Percy Jackson and …").
const MOST_WORDS: usize = 4;

/// A series' name as compared: "The Mistborn Trilogy" is "Mistborn".
pub fn plain(series: &str) -> String {
    let name = KIND_OF_SERIES.replace(series.trim(), "");
    fold(&comparable(&name))
}

/// An author's name as compared, whichever way round it's written: "Rowling, J.K." is
/// "J. K. Rowling".
pub fn author_key(author: &str) -> String {
    let name = comparable(author);
    let mut words: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).collect();
    words.sort_unstable();
    words.join(" ")
}

fn number(text: &str) -> Option<Number> {
    const WORDS: [&str; 12] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
        "twelve",
    ];
    let word = WORDS.iter().position(|w| w.eq_ignore_ascii_case(text));
    word.map_or_else(
        || Number::parse(text),
        |at| Number::parse(&(at + 1).to_string()),
    )
}

/// A series' name as it's shown, when it can be one: some letters, and no word for what kind of
/// series it is.
fn named(series: &str) -> Option<String> {
    let name = KIND_OF_SERIES.replace(series.trim(), "");
    let name = name.trim_matches(|c: char| c.is_whitespace() || ",:;–—-".contains(c));
    let mut name = name.to_owned();
    if name.starts_with("the ") {
        name.replace_range(..1, "T");
    }
    let letters = plain(&name).chars().filter(|c| c.is_alphabetic()).count();
    (letters >= 2).then_some(name)
}

/// The series and number `captures` holds.
fn place(captures: &regex::Captures<'_>) -> Option<Place> {
    Some(Place {
        series: named(&captures["series"])?,
        number: number(&captures["n"]),
    })
}

/// A title without what says which edition it is, after a colon or in brackets.
fn bare(title: &str) -> &str {
    let of_edition = |c: &regex::Captures<'_>, part: &str| EDITION.is_match(c[part].trim());
    let parted = PARTED
        .captures(title)
        .filter(|c| of_edition(c, "rest"))
        .and_then(|c| c.name("lead"));
    let bracketed = || {
        BRACKETED
            .captures(title)
            .filter(|c| of_edition(c, "inside"))
            .and_then(|c| c.name("title"))
    };
    parted
        .or_else(bracketed)
        .map_or(title, |m| m.as_str().trim())
}

/// A title as a service that knows the book would have it: without its edition, or what's in
/// brackets after it.
pub fn asked_as(title: &str) -> &str {
    let title = bare(title);
    BRACKETED
        .captures(title)
        .and_then(|c| c.name("title"))
        .map_or(title, |m| m.as_str())
}

/// The series a title says it's in, with the number it gives.
fn stated(title: &str) -> Option<Place> {
    let inner = |text: &str| {
        NUMBER_OF
            .captures(text)
            .or_else(|| SERIES_NUMBER.captures(text))
            .and_then(|c| place(&c))
    };
    if let Some(brackets) = BRACKETED.captures(title) {
        let inside = brackets["inside"].trim();
        let bare = || BARE_NUMBER.captures(inside).and_then(|c| place(&c));
        if let Some(found) = inner(inside).or_else(bare) {
            return Some(found);
        }
    }
    if let Some(parts) = PARTED.captures(title) {
        let rest = parts["rest"].trim();
        if let Some(only) = ONLY_NUMBER.captures(rest) {
            return Some(Place {
                series: named(&parts["lead"])?,
                number: number(&only["n"]),
            });
        }
        if let Some(found) = inner(rest) {
            return Some(found);
        }
    }
    SERIES_FIRST.captures(title).and_then(|c| place(&c))
}

/// What a title begins with that others by its author may too, with what follows it: up to a
/// colon or a dash, and up to "and" when what's before it reads as a name.
fn leads(title: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    if let Some(parts) = PARTED.captures(title)
        && let Some(name) = named(&parts["lead"])
    {
        found.push((name, fold(&parts["rest"])));
    }
    if let Some(parts) = JOINED.captures(title)
        && let Some(name) = named(&parts["lead"])
        && (2..=MOST_WORDS).contains(&comparable(&name).split(' ').count())
    {
        found.push((name, fold(&parts["rest"])));
    }
    found
}

/// The place of each book without a series, among all the library's: with a series of its author
/// that others are known to be in, or with another book that says or begins the same.
pub fn places(books: &[Book]) -> HashMap<i64, Place> {
    let mut authors: HashMap<String, Vec<&Book>> = HashMap::new();
    for book in books {
        let author = author_key(&book.author);
        if !author.is_empty() {
            authors.entry(author).or_default().push(book);
        }
    }
    let mut found = HashMap::new();
    for books in authors.values() {
        by_one_author(books, &mut found);
    }
    found
}

fn by_one_author(books: &[&Book], found: &mut HashMap<i64, Place>) {
    // Each series' name as first written, by its plain name; the ones known go first.
    let mut names: HashMap<String, String> = HashMap::new();
    for series in books.iter().filter_map(|b| b.series.as_deref()) {
        names
            .entry(plain(series))
            .or_insert_with(|| series.to_owned());
    }
    // What each book says it's in, best told first.
    let mut said: Vec<(&Book, Vec<Place>)> = Vec::new();
    let mut members: HashMap<String, HashSet<String>> = HashMap::new();
    for book in books.iter().filter(|b| b.series.is_none()) {
        let title = bare(&book.title);
        let mut places = Vec::new();
        if let Some(place) = stated(title) {
            let what = place
                .number
                .as_ref()
                .map_or_else(|| fold(title), |n| format!("#{}", n.text));
            members
                .entry(plain(&place.series))
                .or_default()
                .insert(what);
            places.push(place);
        }
        for (series, rest) in leads(title) {
            members.entry(plain(&series)).or_default().insert(rest);
            places.push(Place {
                series,
                number: None,
            });
        }
        said.push((book, places));
    }
    for (_, places) in &said {
        for place in places {
            let key = plain(&place.series);
            if members.get(&key).is_some_and(|m| m.len() > 1) {
                names.entry(key).or_insert_with(|| place.series.clone());
            }
        }
    }
    for (book, places) in said {
        let place = places
            .into_iter()
            .find_map(|p| {
                let series = names.get(&plain(&p.series))?.clone();
                Some(Place { series, ..p })
            })
            // The first of a series often has its name ("The Hunger Games").
            .or_else(|| {
                let series = names.get(&plain(bare(&book.title)))?.clone();
                Some(Place {
                    series,
                    number: None,
                })
            });
        if let Some(place) = place {
            found.insert(book.id, place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each title's place, of books by one author.
    fn of(titles: &[&str]) -> Vec<Option<String>> {
        let books: Vec<Book> = titles
            .iter()
            .zip(1..)
            .map(|(title, id)| Book {
                id,
                title: (*title).into(),
                author: "A. Writer".into(),
                series: None,
            })
            .collect();
        let found = places(&books);
        books
            .iter()
            .map(|b| {
                let place = found.get(&b.id)?;
                let number = place.number.as_ref().map(|n| format!(" {}", n.text));
                Some(format!("{}{}", place.series, number.unwrap_or_default()))
            })
            .collect()
    }

    fn some(places: &[&str]) -> Vec<Option<String>> {
        places
            .iter()
            .map(|p| (!p.is_empty()).then(|| (*p).to_owned()))
            .collect()
    }

    #[test]
    fn titles_that_begin_alike_are_a_series() {
        assert_eq!(
            of(&[
                "Harry Potter and the Philosopher's Stone",
                "Harry Potter and the Chamber of Secrets",
                "The Casual Vacancy",
            ]),
            some(&["Harry Potter", "Harry Potter", ""])
        );
        assert_eq!(
            of(&[
                "Harry Potter und der Stein der Weisen",
                "Harry Potter et la Chambre des secrets",
                "Harry Potter and the Goblet of Fire: Illustrated Edition",
            ]),
            some(&["Harry Potter", "Harry Potter", "Harry Potter"])
        );
        assert_eq!(
            of(&[
                "Mistborn: The Final Empire",
                "Mistborn – The Well of Ascension",
                "Mistborn",
                "Elantris",
            ]),
            some(&["Mistborn", "Mistborn", "Mistborn", ""])
        );
    }

    #[test]
    fn a_title_that_says_its_series_and_number_is_believed_with_another() {
        assert_eq!(
            of(&[
                "The Final Empire (Mistborn, #1)",
                "The Well of Ascension (The Mistborn Trilogy Book Two)",
                "The Hero of Ages: Book Three of Mistborn",
                "Mistborn, Book 3.5: Secret History",
                "The Alloy of Law [Mistborn 4]",
            ]),
            some(&[
                "Mistborn 1",
                "Mistborn 2",
                "Mistborn 3",
                "Mistborn 3.5",
                "Mistborn 4"
            ])
        );
        assert_eq!(
            of(&[
                "Overlord, Vol. 1 (light novel)",
                "Overlord, Vol. 2 (light novel)",
                "Henry IV, Part 1",
                "Henry IV, Part 2",
            ]),
            some(&["Overlord 1", "Overlord 2", "Henry IV 1", "Henry IV 2"])
        );
    }

    #[test]
    fn a_book_alone_or_two_copies_of_one_are_no_series() {
        for titles in [
            &["Harry Potter and the Goblet of Fire"][..],
            &["The Final Empire (Mistborn, #1)"],
            // The same book, once with its subtitle and once as another edition.
            &["Sapiens", "Sapiens: A Brief History of Humankind"],
            &["Educated: A Memoir", "Educated: Large Print Edition"],
            &[
                "Harry Potter and the Goblet of Fire",
                "Harry Potter and the Goblet of Fire: Illustrated Edition",
            ],
            &[
                "The Final Empire (Mistborn, #1)",
                "The Last Empire (Mistborn, #1)",
            ],
            // Too little before "and" to be a series' name.
            &["War and Peace", "War and Remembrance"],
            &["The King and the Rose", "The King and the Thorn"],
            &["2001: A Space Odyssey", "2001: The Making of a Film"],
            &["Catch-22", "Closing Time", "Fahrenheit 451"],
        ] {
            assert_eq!(of(titles), vec![None; titles.len()], "{titles:?}");
        }
    }

    #[test]
    fn a_book_joins_the_series_its_authors_others_are_known_to_be_in() {
        let book = |id, title: &str, author: &str, series: Option<&str>| Book {
            id,
            title: title.into(),
            author: author.into(),
            series: series.map(str::to_owned),
        };
        let found = places(&[
            book(
                1,
                "Catching Fire",
                "Suzanne Collins",
                Some("The Hunger Games"),
            ),
            book(2, "The Hunger Games", "Collins, Suzanne", None),
            book(
                3,
                "Mockingjay (Hunger Games Trilogy, Book 3)",
                "Suzanne Collins",
                None,
            ),
            book(4, "Gregor the Overlander", "Suzanne Collins", None),
            book(5, "The Hunger Games", "Someone Else", None),
            book(
                6,
                "Harry Potter and the Goblet of Fire",
                "J. K. Rowling",
                None,
            ),
            book(7, "Harry Potter and the Cursed Child", "J.K. Rowling", None),
            book(8, "Harry Potter and the Millennium", "A Critic", None),
            book(9, "Mistborn: The Final Empire", "", None),
            book(10, "Mistborn: The Hero of Ages", "", None),
        ]);
        let said = |id| {
            found.get(&id).map(|p| {
                (
                    p.series.as_str(),
                    p.number.as_ref().map(|n| n.text.as_str()),
                )
            })
        };
        assert_eq!(said(1), None, "its own file has said");
        assert_eq!(said(2), Some(("The Hunger Games", None)));
        assert_eq!(said(3), Some(("The Hunger Games", Some("3"))));
        assert_eq!(said(6), Some(("Harry Potter", None)));
        assert_eq!(said(7), Some(("Harry Potter", None)));
        for id in [4, 5, 8, 9, 10] {
            assert_eq!(said(id), None, "{id}");
        }
    }
}
