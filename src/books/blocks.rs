//! A chapter's text as the reader apps lay it out: headings, paragraphs, images and breaks,
//! taken from an EPUB's XHTML by an allowlist. Nothing else in the markup survives: no scripts,
//! styles, forms, frames, attributes or links, and images only as paths inside the book, so
//! what's served can't run anything or reach outside the server. Italics are kept as
//! [`ITALIC_START`] … [`ITALIC_END`] around their text, as the apps read them.

use super::xml::{self, Item};

/// Where italic text starts and ends within a block's text.
pub const ITALIC_START: char = '\u{1}';
pub const ITALIC_END: char = '\u{2}';

/// One block of a chapter, in reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    Paragraph(String),
    /// An image's path inside the book.
    Image(String),
    /// A scene break (`<hr>`).
    Break,
}

impl Block {
    /// The words in its text.
    pub fn words(&self) -> usize {
        match self {
            Self::Heading(text) | Self::Paragraph(text) => text.split_whitespace().count(),
            Self::Image(_) | Self::Break => 0,
        }
    }
}

/// Elements whose content is never read: scripts, styles, the document's head, ruby
/// annotations (read inline, they'd break the words they annotate).
const SKIPPED: &[&str] = &[
    "head", "script", "style", "noscript", "template", "object", "iframe", "rt", "rp", "math",
];
/// Elements that are a paragraph of their own.
const PARAGRAPHS: &[&str] = &["p", "blockquote", "li", "dt", "dd", "figcaption", "pre"];
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
/// Elements that end text written straight into them (`<div>text</div>`) as a paragraph.
const BOUNDARIES: &[&str] = &[
    "body", "div", "section", "article", "aside", "header", "footer", "main", "figure", "table",
    "tr", "td", "th", "ul", "ol", "dl", "nav",
];

/// The block being gathered: whether it's a heading, the depth of the element that opened it
/// (None for text written straight into a boundary), and its text so far.
struct Gathering {
    heading: bool,
    depth: Option<usize>,
    text: String,
}

/// The blocks of the XHTML document `xhtml`, which is at `path` in the book: images are given
/// as paths in the book, and an image pointing outside it is left out.
///
/// # Errors
///
/// When the document isn't well-formed XML or nests too deep.
pub fn blocks(xhtml: &str, path: &str) -> anyhow::Result<Vec<Block>> {
    let mut out = Vec::new();
    let mut skipping = 0usize;
    let mut italic = 0usize;
    let mut open = Gathering {
        heading: false,
        depth: None,
        text: String::new(),
    };
    xml::walk(xhtml, |item, depth| match item {
        Item::Open(e) => {
            let name = e.name.as_str();
            if SKIPPED.contains(&name) {
                skipping += 1;
                return;
            }
            if skipping > 0 {
                return;
            }
            let heading = HEADINGS.contains(&name);
            if heading || PARAGRAPHS.contains(&name) {
                if open.depth.is_none() {
                    flush(&mut open, &mut out);
                    open.heading = heading;
                    open.depth = Some(depth);
                }
            } else if name == "img" || name == "image" {
                let src = if name == "img" {
                    e.attribute("src")
                } else {
                    e.attribute("href")
                };
                if let Some(src) = src.and_then(|s| super::epub::resolve(path, s)) {
                    flush(&mut open, &mut out);
                    out.push(Block::Image(src));
                    // Italics running on past the image carry on in the text after it.
                    if italic > 0 {
                        open.text.push(ITALIC_START);
                    }
                }
            } else if name == "br" {
                open.text.push(' ');
            } else if name == "hr" {
                flush(&mut open, &mut out);
                open.depth = None;
                out.push(Block::Break);
            } else if name == "i" || name == "em" {
                if italic == 0 {
                    open.text.push(ITALIC_START);
                }
                italic += 1;
            } else if BOUNDARIES.contains(&name) && open.depth.is_none() {
                flush(&mut open, &mut out);
            }
        }
        Item::Close(name) => {
            let name = name.as_str();
            if SKIPPED.contains(&name) {
                skipping = skipping.saturating_sub(1);
                return;
            }
            if skipping > 0 {
                return;
            }
            if (name == "i" || name == "em") && italic > 0 {
                italic -= 1;
                if italic == 0 {
                    open.text.push(ITALIC_END);
                }
            } else if open.depth == Some(depth) {
                flush(&mut open, &mut out);
                open.depth = None;
            } else if BOUNDARIES.contains(&name) && open.depth.is_none() {
                flush(&mut open, &mut out);
            }
        }
        Item::Text(t) => {
            if skipping == 0 {
                // The book's own text never carries the italic marks.
                open.text
                    .extend(t.chars().filter(|c| *c != ITALIC_START && *c != ITALIC_END));
            }
        }
    })?;
    flush(&mut open, &mut out);
    Ok(out)
}

/// Ends the block being gathered: its text with white space made single and its italics
/// paired, kept when it has any text. The next block is a paragraph unless said otherwise.
fn flush(open: &mut Gathering, out: &mut Vec<Block>) {
    let text = tidy(&std::mem::take(&mut open.text));
    if !text.is_empty() {
        out.push(if open.heading {
            Block::Heading(text)
        } else {
            Block::Paragraph(text)
        });
    }
    open.heading = false;
}

/// `text` with runs of white space made one space and trimmed, italic marks paired (a start
/// inside italics or an end outside them dropped, one left open closed), white space moved
/// outside them, and italics holding nothing removed.
fn tidy(text: &str) -> String {
    let mut paired = String::with_capacity(text.len());
    let mut inside = false;
    for c in text.chars() {
        match c {
            ITALIC_START if inside => {}
            ITALIC_END if !inside => {}
            ITALIC_START | ITALIC_END => {
                inside = !inside;
                paired.push(c);
            }
            c if c.is_whitespace() => {
                if !paired.ends_with(' ') {
                    paired.push(' ');
                }
            }
            c => paired.push(c),
        }
    }
    if inside {
        paired.push(ITALIC_END);
    }
    let start = format!("{ITALIC_START} ");
    let end = format!(" {ITALIC_END}");
    let empty = format!("{ITALIC_START}{ITALIC_END}");
    let mut text = paired;
    loop {
        let next = text
            .replace(&start, &format!(" {ITALIC_START}"))
            .replace(&end, &format!("{ITALIC_END} "))
            .replace(&empty, "")
            .replace("  ", " ");
        if next == text {
            break;
        }
        text = next;
    }
    let text = text.trim();
    if text.chars().all(|c| c == ITALIC_START || c == ITALIC_END) {
        String::new()
    } else {
        text.to_owned()
    }
}

/// The text of a heading, without its italics, at most `most` characters: a chapter's title.
pub fn plain_title(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| *c != ITALIC_START && *c != ITALIC_END)
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Block {
        Block::Paragraph(text.replace('[', "\u{1}").replace(']', "\u{2}"))
    }

    #[test]
    fn keeps_headings_paragraphs_images_and_breaks_only() {
        let xhtml = r#"<?xml version="1.0"?><!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Not text</title>
<style>p { color: red }</style><script>alert(1)</script></head>
<body onload="evil()"><section><h1 class="c">Chapter <em>One</em></h1>
<p>It <i>began</i>  at
 dawn.<br/>Then &amp; there.</p><script>steal()</script>
<form><input value="x"/></form>
<p><a href="https://example.com/track">A link</a>'s text stays, not its address.</p>
<hr/><div>Loose text <b>in a div</b></div>
<p><img src="../images/a%20b.png" alt="x"/></p>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="../images/c.jpg"/></svg>
<img src="https://example.com/spy.gif"/><img src="../../../../etc/passwd"/>
<p>Furigana <ruby>漢<rt>かん</rt></ruby>字</p><p>   </p><p><i> </i></p></section></body></html>"#;
        assert_eq!(
            blocks(xhtml, "OEBPS/text/c1.xhtml").unwrap(),
            [
                Block::Heading("Chapter \u{1}One\u{2}".into()),
                p("It [began] at dawn. Then & there."),
                p("A link's text stays, not its address."),
                Block::Break,
                p("Loose text in a div"),
                Block::Image("OEBPS/images/a b.png".into()),
                Block::Image("OEBPS/images/c.jpg".into()),
                p("Furigana 漢字"),
            ]
        );
    }

    #[test]
    fn italics_are_always_paired_and_never_come_from_the_text() {
        assert_eq!(tidy("a\u{1} b \u{2}c"), "a \u{1}b\u{2} c");
        assert_eq!(tidy("\u{1}\u{1}a\u{2}\u{2}b\u{2}"), "\u{1}a\u{2}b");
        assert_eq!(
            tidy("open \u{1}never closed"),
            "open \u{1}never closed\u{2}"
        );
        assert_eq!(tidy("\u{1} \u{2}"), "");
        let xhtml = "<html><body><p>\u{1}not\u{2} <em>a <i>b</i> c</em></p></body></html>";
        assert_eq!(blocks(xhtml, "c.xhtml").unwrap(), [p("not [a b c]")]);
        // An image inside a paragraph splits it; the italics on either side stay paired.
        let xhtml = r#"<html><body><p><i>a <img src="i.png"/> b</i> c</p></body></html>"#;
        assert_eq!(
            blocks(xhtml, "c.xhtml").unwrap(),
            [p("[a]"), Block::Image("i.png".into()), p("[b] c")]
        );
    }

    #[test]
    fn words_and_titles() {
        assert_eq!(p("It [began] at dawn.").words(), 4);
        assert_eq!(Block::Break.words(), 0);
        assert_eq!(plain_title("Chapter \u{1}One\u{2}", 80), "Chapter One");
        assert_eq!(plain_title("abcdef", 3), "abc");
    }

    #[test]
    fn a_malformed_document_is_an_error() {
        assert!(blocks("<html><body><p>open</body></html>", "c.xhtml").is_err());
    }
}
