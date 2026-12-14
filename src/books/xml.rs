//! Reading XML from inside books: the EPUB's container, package and tables of contents, and
//! ComicInfo.xml. Elements nested deeper than [`DEEPEST`] stop the read, so a file nested
//! without end can't exhaust anything; no entity is expanded beyond XML's own and HTML's
//! commonest, so none can multiply.

use anyhow::bail;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Deepest elements may nest.
pub const DEEPEST: usize = 128;

/// An element as it opens: its local name (without a prefix) and its attributes by local name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
}

impl Element {
    /// The value of the attribute of this local name (`role` for `opf:role`).
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// What a walk through a document meets, in order. An empty element (`<a/>`) is an `Open`
/// then a `Close`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Open(Element),
    Close(String),
    Text(String),
}

/// The text of an XML file as bytes: UTF-16 when it starts with UTF-16's byte order mark, else
/// UTF-8 (without its mark), with anything that isn't replaced.
pub fn text(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode_with_bom_removal(bytes).0.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Walks `xml`, handing each element's opening and closing and each run of text to `each`
/// with the depth it's at (the root element is at 1).
///
/// # Errors
///
/// When the XML is malformed or nests deeper than [`DEEPEST`].
pub fn walk(xml: &str, mut each: impl FnMut(Item, usize)) -> anyhow::Result<()> {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0;
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                depth += 1;
                if depth > DEEPEST {
                    bail!("elements nest deeper than {DEEPEST}");
                }
                each(Item::Open(element(&e)), depth);
            }
            Event::Empty(e) => {
                let element = element(&e);
                let name = element.name.clone();
                each(Item::Open(element), depth + 1);
                each(Item::Close(name), depth + 1);
            }
            Event::End(e) => {
                each(Item::Close(e.local_name().as_ref().to_owned()), depth);
                depth = depth.saturating_sub(1);
            }
            Event::Text(t) => each(Item::Text(t.xml10_content().into_owned()), depth),
            Event::CData(c) => each(Item::Text(c.xml10_content().into_owned()), depth),
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref()? {
                    Some(c) => Some(c.to_string()),
                    None => {
                        let name = r.xml10_content();
                        resolve_predefined_entity(&name)
                            .or_else(|| html_entity(&name))
                            .map(str::to_owned)
                    }
                };
                if let Some(text) = resolved {
                    each(Item::Text(text), depth);
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

/// The commonest of HTML's named characters, which XHTML books use through their DTD.
fn html_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "nbsp" => "\u{a0}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "hellip" => "\u{2026}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "laquo" => "\u{ab}",
        "raquo" => "\u{bb}",
        "copy" => "\u{a9}",
        "shy" => "\u{ad}",
        _ => return None,
    })
}

fn element(e: &BytesStart) -> Element {
    let attributes = e
        .attributes()
        .with_checks(false)
        .flatten()
        .filter_map(|a| {
            let value = a.normalized_value(XmlVersion::Implicit1_0).ok()?;
            Some((a.key.local_name().as_ref().to_owned(), value.into_owned()))
        })
        .collect();
    Element {
        name: e.local_name().as_ref().to_owned(),
        attributes,
    }
}

/// What a bit of markup says without it: its text, with blocks (paragraphs, line breaks, list
/// items) apart and runs of white space made one space.
pub fn plain(xml_or_html: &str) -> String {
    let mut out = String::new();
    // Text that isn't XML (an HTML description written loosely) is read as it is, its tags
    // dropped by hand.
    let block = |name: &str| {
        matches!(
            name,
            "p" | "br" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "td"
        )
    };
    if walk(&format!("<x>{xml_or_html}</x>"), |item, _| match item {
        Item::Text(t) => out.push_str(&t),
        Item::Open(e) if block(&e.name) => out.push(' '),
        Item::Close(name) if block(&name) => out.push(' '),
        _ => {}
    })
    .is_err()
    {
        out.clear();
        let mut in_tag = false;
        for c in xml_or_html.chars() {
            match c {
                '<' => in_tag = true,
                '>' if in_tag => {
                    in_tag = false;
                    out.push(' ');
                }
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_elements_text_and_entities() {
        let mut seen = Vec::new();
        walk(
            r#"<?xml version="1.0"?><a x:id="1"><b/>Tom &amp; Jerry&#x21;&nbsp;<![CDATA[<c>]]></a>"#,
            |item, depth| seen.push((item, depth)),
        )
        .unwrap();
        let element = |name: &str, attributes: &[(&str, &str)]| Element {
            name: name.into(),
            attributes: attributes
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        };
        let text: String = seen
            .iter()
            .filter_map(|(i, _)| match i {
                Item::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Tom & Jerry!\u{a0}<c>");
        assert_eq!(seen[0], (Item::Open(element("a", &[("id", "1")])), 1));
        assert_eq!(seen[1], (Item::Open(element("b", &[])), 2));
        assert_eq!(seen[2], (Item::Close("b".into()), 2));
        assert_eq!(seen.last().unwrap(), &(Item::Close("a".into()), 1));
    }

    #[test]
    fn deep_nesting_stops_the_read() {
        let deep = "<a>".repeat(DEEPEST + 1) + &"</a>".repeat(DEEPEST + 1);
        let err = walk(&deep, |_, _| {}).unwrap_err();
        assert!(err.to_string().contains("deeper"), "{err}");
        let fine = "<a>".repeat(DEEPEST) + &"</a>".repeat(DEEPEST);
        walk(&fine, |_, _| {}).unwrap();
    }

    #[test]
    fn entities_a_document_declares_are_never_expanded() {
        let laughs =
            r#"<!DOCTYPE l [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;">]><l>&b;</l>"#;
        let mut text = String::new();
        walk(laughs, |item, _| {
            if let Item::Text(t) = item {
                text.push_str(&t);
            }
        })
        .unwrap();
        assert_eq!(text, "");
    }

    #[test]
    fn plain_text_from_markup() {
        assert_eq!(
            plain("<p>One <i>two</i></p>\n<p>three</p>"),
            "One two three"
        );
        assert_eq!(plain("<p>Loose <br> HTML"), "Loose HTML");
        assert_eq!(text(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(text(b"\xFF\xFEh\0i\0"), "hi");
    }
}
