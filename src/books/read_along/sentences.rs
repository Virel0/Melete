//! A book's text cut into sentences, and sentences into the words two tellings of them are
//! compared by. Sentences are found by rule from their punctuation, in any script that has some;
//! a wrong cut makes a highlight a little longer or shorter, nothing worse.

use std::ops::Range;

use crate::books::blocks::{ITALIC_END, ITALIC_START};

/// What ends a sentence when white space follows.
const ENDS: &[char] = &['.', '!', '?', '…', '؟', '۔', '।'];
/// What ends one whatever follows: scripts written without spaces.
const FULL_WIDTH_ENDS: &[char] = &['。', '！', '？', '．'];
/// What may follow an end and still belong to the sentence.
const CLOSERS: &[char] = &[
    '"',
    '\'',
    '”',
    '’',
    '»',
    ')',
    ']',
    '」',
    '』',
    '）',
    ITALIC_START,
    ITALIC_END,
];
/// Words a full stop shortens rather than ends a sentence with, as they're folded.
const SHORTENED: &[&str] = &[
    "mr", "mrs", "ms", "dr", "st", "prof", "rev", "capt", "col", "gen", "lt", "sgt", "hon", "jr",
    "sr", "vs", "etc", "eg", "ie", "no", "vol", "ch", "fig", "mme", "mlle", "mm",
];

/// The sentences of `text`, as ranges of its characters (Unicode code points, the italic marks
/// counted), in order: without the white space between them, and none that says nothing.
pub fn sentences(text: &str) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        let full_width = FULL_WIDTH_ENDS.contains(&c);
        if !full_width && !ENDS.contains(&c) {
            continue;
        }
        while at < chars.len()
            && (ENDS.contains(&chars[at])
                || FULL_WIDTH_ENDS.contains(&chars[at])
                || CLOSERS.contains(&chars[at]))
        {
            at += 1;
        }
        let ends = full_width
            || at == chars.len()
            || (chars[at].is_whitespace() && !carries_on(&chars, from, at, c));
        if ends {
            push(&chars, from..at, &mut out);
            from = at;
        }
    }
    push(&chars, from..chars.len(), &mut out);
    out
}

/// Whether the sentence that began at `from` goes on past the end mark `c` before `at`: after
/// a shortened word or an initial, or when what follows starts in lower case.
fn carries_on(chars: &[char], from: usize, at: usize, c: char) -> bool {
    let next = chars[at..]
        .iter()
        .find(|c| !c.is_whitespace() && !CLOSERS.contains(c) && !['“', '‘', '«', '('].contains(c));
    if next.is_some_and(|c| c.is_lowercase()) {
        return true;
    }
    if c != '.' {
        return false;
    }
    let before: String = chars[from..at]
        .iter()
        .rev()
        .skip_while(|c| !c.is_alphanumeric())
        .take_while(|c| c.is_alphanumeric())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let initial =
        before.chars().count() == 1 && before.chars().all(char::is_uppercase) && before != "I";
    initial || SHORTENED.contains(&crate::search_keys::fold(&before).as_str())
}

/// Adds `range` without the white space around it, when it says anything.
fn push(chars: &[char], range: Range<usize>, out: &mut Vec<Range<usize>>) {
    let blank = |c: &char| c.is_whitespace();
    let text = &chars[range.clone()];
    if !text.iter().any(|c| c.is_alphanumeric()) {
        // Marks alone ("* * *", a closing quote cut off) go with the sentence before.
        return;
    }
    let start = range.start + text.iter().take_while(|c| blank(c)).count();
    let end = range.end - text.iter().rev().take_while(|c| blank(c)).count();
    out.push(start..end);
}

/// Whether `c` is of a script written without spaces, where each character stands for a word.
fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// The words of `text` as they're compared: folded, apostrophes gone ("don't" is "dont"), cut
/// at anything else that isn't a letter or digit, and each character of a script written
/// without spaces a word of its own.
pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut end = |word: &mut String| {
        let folded = crate::search_keys::fold(word);
        if !folded.is_empty() {
            words.push(folded);
        }
        word.clear();
    };
    for c in text.chars() {
        if unspaced(c) {
            end(&mut word);
            if c.is_alphanumeric() {
                word.push(c);
                end(&mut word);
            }
        } else if c.is_alphanumeric() || ('\u{0300}'..='\u{036f}').contains(&c) {
            word.push(c);
        } else if !matches!(c, '\'' | '’' | ITALIC_START | ITALIC_END) {
            end(&mut word);
        }
    }
    end(&mut word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        sentences(text)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect()
    }

    #[test]
    fn sentences_end_where_a_reader_would_pause() {
        for (text, expected) in [
            ("One. Two! Three?", vec!["One.", "Two!", "Three?"]),
            (
                "“Go.” He went. “Why?” she asked. “No idea…” Then dark.",
                vec![
                    "“Go.”",
                    "He went.",
                    "“Why?” she asked.",
                    "“No idea…”",
                    "Then dark.",
                ],
            ),
            (
                "Mr. Vane met Dr. J. R. Holt at 3.15 p.m. on Main St. today.",
                vec!["Mr. Vane met Dr. J. R. Holt at 3.15 p.m. on Main St. today."],
            ),
            ("It was I. She knew.", vec!["It was I.", "She knew."]),
            ("Wait... what? Yes.", vec!["Wait... what?", "Yes."]),
            (
                "海は静かだった。「行こう。」彼は言った。",
                vec!["海は静かだった。", "「行こう。」", "彼は言った。"],
            ),
            ("  No end mark  ", vec!["No end mark"]),
            ("* * *", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(cut(text), expected, "{text}");
        }
        // The italic marks are counted, and stay with their sentence.
        assert_eq!(sentences("\u{1}Run.\u{2} He ran."), [0..6, 7..14]);
    }

    #[test]
    fn words_are_compared_without_how_theyre_written() {
        assert_eq!(
            words("“Don’t,” said Zoë—the mind-killer; \u{1}No\u{2}!"),
            ["dont", "said", "zoe", "the", "mind", "killer", "no"]
        );
        assert_eq!(words("第1章 海へ"), ["第", "1", "章", "海", "へ"]);
        assert_eq!(words("… — !"), Vec::<String>::new());
    }
}
