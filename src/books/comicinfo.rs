//! What a comic's `ComicInfo.xml` says (the schema comic tools share): its series, number,
//! title, people, year, language, whether it's manga and reads right to left, its age rating,
//! and what each page is.

use super::xml::{self, Item};
use super::{Direction, Role, naming};

/// Largest ComicInfo.xml read, in bytes.
pub const MOST_BYTES: u64 = 1 << 20;
/// Longest summary kept, in characters.
const LONGEST_SUMMARY: usize = 10_000;

/// One page as ComicInfo describes it: by its image's place among the archive's images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInfo {
    pub image: usize,
    /// FrontCover, Story, Advertisement, Deleted…
    pub kind: Option<String>,
    pub double: bool,
}

/// What a ComicInfo.xml says.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ComicInfo {
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<naming::Number>,
    pub volume: Option<naming::Number>,
    pub summary: Option<String>,
    pub year: Option<i64>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub language: Option<String>,
    pub creators: Vec<(Role, String)>,
    pub direction: Option<Direction>,
    pub age_rating: Option<i64>,
    pub isbn: Option<String>,
    /// Whether it says it's in black and white (`BlackAndWhite`): Some(false) for colour,
    /// None when it doesn't say.
    pub black_and_white: Option<bool>,
    pub pages: Vec<PageInfo>,
}

/// The fields that name people, and what they did.
const PEOPLE: &[(&str, Role)] = &[
    ("Writer", Role::Author),
    ("Penciller", Role::Illustrator),
    ("Inker", Role::Illustrator),
    ("Colorist", Role::Colorist),
    ("Letterer", Role::Letterer),
    ("CoverArtist", Role::Cover),
    ("Editor", Role::Editor),
    ("Translator", Role::Translator),
];

/// Reads a ComicInfo.xml.
///
/// # Errors
///
/// When it's malformed or nests too deep.
pub fn parse(text: &str) -> anyhow::Result<ComicInfo> {
    let mut info = ComicInfo::default();
    let mut open: Option<String> = None;
    let mut value = String::new();
    xml::walk(text, |item, depth| match item {
        Item::Open(e) if e.name == "Page" => {
            if let Some(image) = e.attribute("Image").and_then(|i| i.trim().parse().ok()) {
                info.pages.push(PageInfo {
                    image,
                    kind: e
                        .attribute("Type")
                        .map(str::to_owned)
                        .filter(|t| !t.is_empty()),
                    double: e
                        .attribute("DoublePage")
                        .is_some_and(|d| d.eq_ignore_ascii_case("true")),
                });
            }
        }
        Item::Open(e) if depth == 2 => {
            open = Some(e.name);
            value.clear();
        }
        Item::Text(t) if open.is_some() && value.len() < 64 * 1024 => value.push_str(&t),
        Item::Close(name) if open.as_deref() == Some(name.as_str()) => {
            open = None;
            let text = value.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                field(&mut info, &name, text);
            }
        }
        _ => {}
    })?;
    Ok(info)
}

fn field(info: &mut ComicInfo, name: &str, text: String) {
    let list = |text: &str| -> Vec<String> {
        text.split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    match name {
        "Title" => info.title = Some(text),
        "Series" => info.series = Some(text),
        "Number" => info.number = naming::Number::parse(&text),
        "Volume" => info.volume = naming::Number::parse(&text),
        "Summary" => info.summary = Some(xml::plain(&text).chars().take(LONGEST_SUMMARY).collect()),
        "Year" => info.year = text.parse().ok().filter(|y| (1000..3000).contains(y)),
        "Publisher" => info.publisher = Some(text),
        "Genre" => info.genres = list(&text),
        "LanguageISO" => info.language = Some(text),
        "Manga" => {
            info.direction = match text.as_str() {
                "YesAndRightToLeft" | "Yes" => Some(Direction::RightToLeft),
                "No" => Some(Direction::LeftToRight),
                _ => None,
            };
        }
        "AgeRating" => info.age_rating = age(&text),
        "GTIN" => info.isbn = naming::isbn13(&text),
        "BlackAndWhite" => {
            info.black_and_white = match text.as_str() {
                "Yes" => Some(true),
                "No" => Some(false),
                _ => None,
            };
        }
        _ => {
            if let Some((_, role)) = PEOPLE.iter().find(|(field, _)| *field == name) {
                for person in list(&text) {
                    if !info.creators.iter().any(|(r, p)| r == role && *p == person) {
                        info.creators.push((*role, person));
                    }
                }
            }
        }
    }
}

/// The age a ComicInfo `AgeRating` is for; None when it's unknown or pending.
pub fn age(rating: &str) -> Option<i64> {
    Some(match rating.trim() {
        "Everyone" | "G" | "Early Childhood" => 0,
        "Kids to Adults" => 6,
        "PG" => 8,
        "Everyone 10+" => 10,
        "Teen" => 13,
        "MA15+" => 15,
        "M" | "Mature 17+" => 17,
        "Adults Only 18+" | "R18+" | "X18+" => 18,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whether_it_says_its_black_and_white() {
        let said = |value: &str| {
            parse(&format!(
                "<ComicInfo><Series>Berserk</Series><BlackAndWhite>{value}</BlackAndWhite></ComicInfo>"
            ))
            .unwrap()
            .black_and_white
        };
        assert_eq!(said("Yes"), Some(true));
        assert_eq!(said("No"), Some(false));
        assert_eq!(said("Unknown"), None);
        assert_eq!(parse("<ComicInfo/>").unwrap().black_and_white, None);
    }

    #[test]
    fn reads_a_comicinfo() {
        let info = parse(
            r#"<?xml version="1.0"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>The Boy</Title>
  <Series>Some Manga</Series>
  <Number>10.5</Number>
  <Volume>2</Volume>
  <Summary>A &lt;i&gt;boy&lt;/i&gt; and a ball.</Summary>
  <Year>2019</Year>
  <Writer>Author One, Author Two</Writer>
  <Penciller>Artist</Penciller>
  <Inker>Artist</Inker>
  <Genre>Sports; Drama</Genre>
  <LanguageISO>ja</LanguageISO>
  <Manga>YesAndRightToLeft</Manga>
  <AgeRating>Teen</AgeRating>
  <GTIN>978-0-441-17271-9</GTIN>
  <Pages>
    <Page Image="0" Type="FrontCover"/>
    <Page Image="3" DoublePage="True"/>
  </Pages>
</ComicInfo>"#,
        )
        .unwrap();
        assert_eq!(info.title.as_deref(), Some("The Boy"));
        assert_eq!(info.series.as_deref(), Some("Some Manga"));
        assert_eq!(info.number.map(|n| n.text).as_deref(), Some("10.5"));
        assert_eq!(info.volume.map(|n| n.text).as_deref(), Some("2"));
        assert_eq!(info.summary.as_deref(), Some("A boy and a ball."));
        assert_eq!(info.year, Some(2019));
        assert_eq!(
            info.creators,
            [
                (Role::Author, "Author One".to_owned()),
                (Role::Author, "Author Two".to_owned()),
                (Role::Illustrator, "Artist".to_owned())
            ]
        );
        assert_eq!(info.genres, ["Sports", "Drama"]);
        assert_eq!(info.direction, Some(Direction::RightToLeft));
        assert_eq!(info.age_rating, Some(13));
        assert_eq!(info.isbn.as_deref(), Some("9780441172719"));
        assert_eq!(
            info.pages,
            [
                PageInfo {
                    image: 0,
                    kind: Some("FrontCover".into()),
                    double: false
                },
                PageInfo {
                    image: 3,
                    kind: None,
                    double: true
                }
            ]
        );
    }

    #[test]
    fn unknown_ratings_and_directions_are_none() {
        assert_eq!(age("Unknown"), None);
        assert_eq!(age("Rating Pending"), None);
        assert_eq!(age("X18+"), Some(18));
        let info = parse("<ComicInfo><Manga>Unknown</Manga></ComicInfo>").unwrap();
        assert_eq!(info.direction, None);
        let info = parse("<ComicInfo><Manga>No</Manga></ComicInfo>").unwrap();
        assert_eq!(info.direction, Some(Direction::LeftToRight));
        assert!(parse("<ComicInfo><Title>x</ComicInfo>").is_err());
    }
}
