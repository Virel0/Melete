//! Release names for what a tracker lists by title alone, with its author, format and language
//! beside it: written into one name, they're decided on as any other release's is.

use super::{FORMATS, parse};
use crate::search::comparable;

/// The format the release `files` are of, under Torznab `category`: an ebook's when exactly one
/// of its files can be the book, a comic's or an audiobook's (3030) whatever their number. None
/// when they hold no such file, or several ebooks that can't be told apart.
pub fn format_held(files: &[String], category: i64) -> Option<&'static str> {
    let count = |format: &str| {
        let endings = FORMATS.iter().find(|(name, _)| *name == format);
        files
            .iter()
            .filter_map(|f| f.rsplit_once('.'))
            .filter(|(_, e)| endings.is_some_and(|(_, all)| all.contains(&&*e.to_lowercase())))
            .count()
    };
    let first = |formats: &[&'static str]| formats.iter().copied().find(|f| count(f) > 0);
    match category {
        7030 => first(&["CBZ", "CBR", "CB7", "PDF"]),
        3030 => first(&["M4B", "MP3", "M4A", "FLAC"]),
        // MOBI and AZW3 are said too, so that they're refused by name.
        _ => first(&["EPUB", "PDF", "MOBI", "AZW3"]).filter(|f| count(f) == 1),
    }
}

/// `title` with its `author` when it doesn't name them, and its `format` and `language` when
/// they're known: "Title - Author [EPUB] [English]".
pub fn full_name(
    title: &str,
    author: Option<&str>,
    format: Option<&str>,
    language: Option<&str>,
) -> String {
    let mut name = title.trim().to_owned();
    if let Some(author) = author {
        let has = comparable(title);
        let has: Vec<&str> = has.split(' ').collect();
        if !comparable(author).split(' ').all(|w| has.contains(&w)) {
            name = format!("{name} - {author}");
        }
    }
    if let Some(format) = format {
        name = format!("{name} [{format}]");
    }
    // Only a language that's understood: "Unknown" says nothing.
    if let Some(language) = language.filter(|l| parse(l).language.is_some()) {
        name = format!("{name} [{language}]");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(files: &[&str], category: i64) -> Option<&'static str> {
        let files: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
        format_held(&files, category)
    }

    #[test]
    fn a_book_is_one_file_and_a_comic_or_audiobook_any_number() {
        assert_eq!(held(&["A.epub", "A.mobi", "note.txt"], 7020), Some("EPUB"));
        assert_eq!(held(&["A.PDF"], 7020), Some("PDF"));
        assert_eq!(held(&["A.mobi"], 7020), Some("MOBI"));
        assert_eq!(held(&["A.epub", "B.epub", "all.pdf"], 7020), None);
        assert_eq!(held(&["A.rtf"], 7020), None);
        assert_eq!(held(&["v1.cbz", "v2.cbz"], 7030), Some("CBZ"));
        assert_eq!(held(&["1.mp3", "2.mp3", "cover.jpg"], 3030), Some("MP3"));
        assert_eq!(held(&[], 3030), None);
    }

    #[test]
    fn writes_a_name_with_what_the_title_leaves_out() {
        assert_eq!(
            full_name(
                "Salt Roads - Odile Renn",
                Some("Odile Renn"),
                Some("EPUB"),
                Some("English")
            ),
            "Salt Roads - Odile Renn [EPUB] [English]"
        );
        assert_eq!(
            full_name(
                "Salt Roads",
                Some("Renn, Odile, 1801-1870"),
                Some("PDF"),
                Some("Unknown")
            ),
            "Salt Roads - Renn, Odile, 1801-1870 [PDF]"
        );
        assert_eq!(full_name("Salt Roads", None, None, None), "Salt Roads");
    }
}
