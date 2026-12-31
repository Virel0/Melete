//! Light novels, which releases name as manga are named: by series and volume, without the
//! author ("[Group] Title Vol. 11 (Light Novel) [EPUB]"). One that says it's a light novel is
//! taken by its title and volume alone; its own title and author are checked before it's in the
//! library, as every book's are.

use super::pick::after_title;
use crate::search::comparable;

/// A title or name as compared: a volume, however it's written ("Vol. 5", "Volume 05", "v05"),
/// is "vol" and its number.
fn with_volume(title: &str) -> Vec<String> {
    let comparable = comparable(title);
    let words: Vec<&str> = comparable.split(' ').filter(|w| !w.is_empty()).collect();
    let digits = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    let number = |w: &str| match w.trim_start_matches('0') {
        "" => "0".to_owned(),
        n => n.to_owned(),
    };
    let mut out = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let next = words.get(i + 1).copied().unwrap_or_default();
        if matches!(words[i], "vol" | "volume" | "v") && digits(next) {
            out.extend(["vol".to_owned(), number(next)]);
            i += 2;
        } else if let Some(n) = words[i].strip_prefix('v').filter(|n| digits(n)) {
            out.extend(["vol".to_owned(), number(n)]);
            i += 1;
        } else {
            out.push(words[i].to_owned());
            i += 1;
        }
    }
    out
}

/// Whether `words` says "light novel" or "light novels" somewhere, or "LN".
fn says_light_novel(words: &[String]) -> bool {
    words
        .windows(2)
        .any(|w| w[0] == "light" && (w[1] == "novel" || w[1] == "novels"))
        || words.iter().any(|w| w == "ln")
}

/// The words of a title, its volume as [`with_volume`] has it, without "(light novel)" at its end.
pub(crate) fn title_words(title: &str) -> Vec<String> {
    let mut words = with_volume(title);
    if words.len() > 2 && words.ends_with(&["light".to_owned(), "novel".to_owned()]) {
        words.truncate(words.len() - 2);
    }
    words
}

/// `name` without the groups it starts with: "[Group] Title" is "Title".
fn without_groups(name: &str) -> &str {
    let mut name = name.trim_start();
    while let Some((_, rest)) = name.strip_prefix('[').and_then(|n| n.split_once(']')) {
        name = rest.trim_start();
    }
    name
}

/// Whether release `name` says it's a light novel and is `title` by `author`: the title and its
/// volume first, then nothing that makes it another one or several. The author needn't be named.
pub(super) fn is_it(name: &str, title: &str, author: &str) -> bool {
    let words = with_volume(without_groups(name));
    let title = title_words(title);
    if title.is_empty() || !says_light_novel(&words) || !words.starts_with(&title) {
        return false;
    }
    let author = comparable(author);
    match words.get(title.len()).map(String::as_str) {
        None => true,
        // A volume, when none is wanted, or the last of several.
        Some("vol") => false,
        Some(next) if next.bytes().all(|b| b.is_ascii_digit()) => next.len() == 4,
        Some(next) => {
            matches!(next, "light" | "ln" | "novel")
                || after_title(next)
                || author.split(' ').any(|a| a == next)
        }
    }
}

/// What Nyaa is asked for a wanted book: the words of its title before the volume, as volumes are
/// written every way, and without those with an apostrophe, which it splits.
pub fn nyaa_query(title: &str) -> String {
    let title = title.to_lowercase().replace('’', "'");
    let title = title.split("(light novel").next().unwrap_or_default();
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    let numbered = |i: usize| {
        words
            .get(i + 1)
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    };
    let end = (1..words.len())
        .find(|&i| matches!(words[i], "vol" | "volume" | "v") && numbered(i))
        .unwrap_or(words.len());
    let plain: Vec<&str> = words[..end]
        .iter()
        .copied()
        .filter(|w| !w.contains('\''))
        .collect();
    if plain.is_empty() {
        words.join(" ")
    } else {
        plain.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTHOR: &str = "Rin Asakura";

    #[test]
    fn a_light_novel_is_told_by_its_title_and_volume() {
        let title = "The Made-up Kingdom's Clerk, Vol. 5 (light novel)";
        for name in [
            "[TWeBL] The Made-up Kingdom's Clerk, Vol. 5 (Light Novel) [EPUB]",
            "The Made-up Kingdom’s Clerk Volume 05 [Light Novel][Epub]",
            "[Group][LN] Made-up Kingdom's Clerk v05 - Rin Asakura (Light Novel) [EPUB]",
        ] {
            assert!(is_it(name, title, AUTHOR), "{name}");
        }
        for name in [
            // Another volume, several, another book, or a manga.
            "[TWeBL] The Made-up Kingdom's Clerk, Vol. 6 (Light Novel) [EPUB]",
            "The Made-up Kingdom's Clerk V05-06 (Light Novel) [epub]",
            "The Made-up Kingdom's Clerk Light Novels (Vol. 1-13, epub)",
            "New Tales of The Made-up Kingdom's Clerk Vol. 5 (Light Novel) [EPUB]",
            "The Made-up Kingdom's Clerk v05 (Digital) [CBZ]",
        ] {
            assert!(!is_it(name, title, AUTHOR), "{name}");
        }
    }

    #[test]
    fn a_title_without_a_volume_isnt_one_of_a_series() {
        let title = "A Letter From Winter";
        assert!(is_it(
            "A Letter From Winter - Light Novel.epub",
            title,
            AUTHOR
        ));
        assert!(!is_it(
            "A Letter From Winter Vol. 2 (Light Novel) [EPUB]",
            title,
            AUTHOR
        ));
        assert!(!is_it(
            "A Letter From Winter Returns (Light Novel) [EPUB]",
            title,
            AUTHOR
        ));
    }

    #[test]
    fn nyaa_is_asked_for_the_title_before_its_volume() {
        assert_eq!(
            nyaa_query("The Made-up Kingdom's Clerk, Vol. 5 (light novel)"),
            "the made up clerk"
        );
        assert_eq!(nyaa_query("A Letter From Winter"), "a letter from winter");
        assert_eq!(nyaa_query("Volume 2"), "volume 2");
    }
}
