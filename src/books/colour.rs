//! Whether a name says its comic is coloured: a coloured edition's series name on MangaUpdates
//! ("Berserk (Colored)"), and later a release's name. The words: "Colored" (or "Coloured",
//! as in "Official Colored" and "Digital Colored Comics"), "Full Color" ("Full Colour") and
//! カラー ("colour" in Japanese), each as a word of its own.

/// Whether `word` (lower case) is "color" or "colour".
fn is_colour(word: &str) -> bool {
    word == "color" || word == "colour"
}

/// Whether `word` (lower case) alone says coloured.
fn says_it(word: &str) -> bool {
    word == "colored" || word == "coloured" || word.contains("カラー")
}

/// The words of `text`, split on anything but letters and digits.
fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether `name` says it's coloured.
pub fn says_coloured(name: &str) -> bool {
    let words: Vec<String> = words(name).into_iter().map(str::to_lowercase).collect();
    words.iter().enumerate().any(|(i, word)| {
        says_it(word) || (word == "full" && words.get(i + 1).is_some_and(|next| is_colour(next)))
    })
}

/// `text`'s words without those saying it's coloured, joined by spaces: "Berserk (Colored)" is
/// "Berserk", "JoJo Official Colored v01" is "JoJo v01", "Dragon Ball Full Color" is "Dragon
/// Ball". A coloured edition's releases word its colour their own way, so a series is matched
/// on the rest.
pub fn without_colour_words(text: &str) -> String {
    let words = words(text);
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let mut kept = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let next = lower.get(i + 1).map(String::as_str).unwrap_or_default();
        if (lower[i] == "official" && says_it(next)) || (lower[i] == "full" && is_colour(next)) {
            i += 2;
        } else if says_it(&lower[i]) {
            i += 1;
        } else {
            kept.push(words[i]);
            i += 1;
        }
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_a_coloured_edition_goes_by() {
        for name in [
            "Berserk (Colored)",
            "One Piece - Digital Colored Comics",
            "Dragon Ball Full Color",
            "Akira Full Colour Edition",
            "JoJo Official Colored",
            "ワンピース カラー版",
            "Naruto [Coloured]",
        ] {
            assert!(says_coloured(name), "{name}");
        }
        for name in [
            "Berserk",
            "Discolored Memories",
            "Full Metal Alchemist",
            "The Color of Magic",
            "Colorful",
        ] {
            assert!(!says_coloured(name), "{name}");
        }
    }

    #[test]
    fn colour_words_are_left_out_and_the_rest_kept() {
        for (text, rest) in [
            ("Berserk (Colored)", "Berserk"),
            ("JoJo Official Colored v01", "JoJo v01"),
            ("Dragon Ball Full Color", "Dragon Ball"),
            (
                "One Piece - Digital Colored Comics v05",
                "One Piece Digital Comics v05",
            ),
            ("ワンピース カラー版 第1巻", "ワンピース 第1巻"),
            ("Naruto [Coloured] Vol. 3", "Naruto Vol 3"),
            ("The Color of Magic", "The Color of Magic"),
            ("Full Metal Alchemist", "Full Metal Alchemist"),
            ("Official Guide", "Official Guide"),
        ] {
            assert_eq!(without_colour_words(text), rest, "{text}");
        }
    }
}
