//! Whether a name says its comic is coloured: a coloured edition's series name on MangaUpdates
//! ("Berserk (Colored)"), and later a release's name. The words: "Colored" (or "Coloured",
//! as in "Official Colored" and "Digital Colored Comics"), "Full Color" ("Full Colour") and
//! カラー ("colour" in Japanese), each as a word of its own.

/// Whether `name` says it's coloured.
pub fn says_coloured(name: &str) -> bool {
    if name.contains("カラー") {
        return true;
    }
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.iter().enumerate().any(|(i, word)| {
        let colour = |w: &str| w == "color" || w == "colour";
        word == "colored"
            || word == "coloured"
            || (word == "full" && words.get(i + 1).is_some_and(|next| colour(next)))
    })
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
}
