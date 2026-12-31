//! What an EPUB (2 or 3) says about itself, from its container and package document (OPF):
//! title, creators with their roles, language, ISBN, publisher, date, description, subjects,
//! series (Calibre's or EPUB 3's collections), the way pages turn, the cover, and whether it's
//! copy protected. Read through [`super::archive`] and [`super::xml`], so a hostile file can't
//! do more than fail.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Context;

use super::archive::Archive;
use super::xml::{self, Item};
use super::{Direction, Role, naming};

/// Largest container, package or table of contents read, in bytes.
pub const MOST_XML: u64 = 8 << 20;
/// Longest description kept, in characters.
pub(crate) const LONGEST_DESCRIPTION: usize = 10_000;
/// Most subjects kept.
pub(crate) const MOST_SUBJECTS: usize = 50;

/// Encryption that only hides fonts (IDPF's and Adobe's font obfuscation), which isn't copy
/// protection.
const FONT_OBFUSCATION: &[&str] = &[
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];
/// Files only copy-protected EPUBs carry: Adobe's, Apple's and Readium LCP's.
const PROTECTION_FILES: &[&str] = &[
    "META-INF/rights.xml",
    "META-INF/sinf.xml",
    "META-INF/license.lcpl",
];

/// What an EPUB says about itself.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Epub {
    /// Where its package document is in the archive.
    pub package: String,
    pub title: Option<String>,
    /// Who made it, in the order given, with what they did.
    pub creators: Vec<(Role, String)>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub published: Option<String>,
    pub description: Option<String>,
    pub subjects: Vec<String>,
    pub series: Option<String>,
    pub series_number: Option<naming::Number>,
    pub direction: Option<Direction>,
    /// The cover image's path in the archive.
    pub cover: Option<String>,
    /// Whether it's copy protected; such a book is listed but never served.
    pub drm: bool,
}

/// A manifest item: its path in the archive, media type and properties.
#[derive(Debug, Clone)]
struct ManifestItem {
    path: String,
    media_type: String,
    properties: String,
}

/// Reads what the EPUB at `path` says about itself.
///
/// # Errors
///
/// When it isn't a ZIP, has no container or package, or either is malformed or too large.
pub fn read(path: &Path) -> anyhow::Result<Epub> {
    let mut archive = Archive::open(path)?;
    let container = xml::text(
        &archive
            .read("META-INF/container.xml", MOST_XML)
            .context("no META-INF/container.xml; is it an EPUB?")?,
    );
    let package = package_path(&container)?;
    let opf = xml::text(
        &archive
            .read(&package, MOST_XML)
            .with_context(|| format!("reading its package {package}"))?,
    );
    let mut epub = parse_package(&opf, &package)?;
    epub.drm = protected(&mut archive)?;
    if let Some(cover) = &epub.cover
        && !archive.contains(cover)
    {
        epub.cover = None;
    }
    Ok(epub)
}

/// The package document's path, from `META-INF/container.xml`.
pub(crate) fn package_path(container: &str) -> anyhow::Result<String> {
    let mut found = None;
    xml::walk(container, |item, _| {
        if let Item::Open(e) = item
            && e.name == "rootfile"
            && found.is_none()
            && e.attribute("media-type")
                .is_none_or(|t| t == "application/oebps-package+xml")
        {
            found = e.attribute("full-path").and_then(|p| resolve("", p));
        }
    })?;
    found.context("its container names no package")
}

/// `href` (percent-encoded, relative to the file at `base`) as a path in the archive, or None
/// when it leaves the archive or points outside it (another site, a fragment only).
pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    if href.is_empty() || href.contains(':') {
        return None;
    }
    let decoded = percent_decode(href);
    let mut parts: Vec<&str> = Vec::new();
    if !decoded.starts_with('/') {
        // The base is a file: its folder is everything before its name.
        parts.extend(base.split('/'));
        parts.pop();
    }
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    super::archive::safe_name(&parts.join("/"))
}

/// `text` with its `%XX` escapes decoded (as UTF-8, anything else replaced).
fn percent_decode(text: &str) -> String {
    let hex = |b: u8| char::from(b).to_digit(16);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(high), Some(low)) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether the EPUB is copy protected: it carries a DRM scheme's own file, or its
/// `encryption.xml` encrypts something by more than font obfuscation.
pub(crate) fn protected(archive: &mut Archive) -> anyhow::Result<bool> {
    if PROTECTION_FILES.iter().any(|f| archive.contains(f)) {
        return Ok(true);
    }
    if !archive.contains("META-INF/encryption.xml") {
        return Ok(false);
    }
    let encryption = xml::text(&archive.read("META-INF/encryption.xml", MOST_XML)?);
    let mut drm = false;
    xml::walk(&encryption, |item, _| {
        if let Item::Open(e) = item
            && e.name == "EncryptionMethod"
            && e.attribute("Algorithm")
                .is_none_or(|a| !FONT_OBFUSCATION.contains(&a))
        {
            drm = true;
        }
    })?;
    Ok(drm)
}

/// The fields of the package's metadata being read.
#[derive(Default)]
struct Reading {
    /// The metadata element open, with its attributes, and its text so far.
    open: Option<xml::Element>,
    text: String,
    /// Creators and contributors by their order, with the role their own attribute gives
    /// and their id, for EPUB 3's refinements.
    creators: Vec<(Option<String>, Option<Role>, bool, String)>,
    titles: Vec<(Option<String>, String)>,
    identifiers: Vec<(Option<String>, String)>,
    dates: Vec<(Option<String>, String)>,
    /// EPUB 3's `<meta refines="#id" property="…">value</meta>`, by id then property.
    refines: HashMap<String, Vec<(String, String)>>,
    /// Language, publisher, description and subjects, by element name, in order.
    fields: Vec<(String, String)>,
    /// EPUB 3's collections by id, and Calibre's series.
    collections: Vec<(Option<String>, String)>,
    calibre_series: Option<String>,
    calibre_index: Option<String>,
    cover_id: Option<String>,
    manifest: std::collections::BTreeMap<String, ManifestItem>,
    spine_direction: Option<String>,
}

/// Reads the package document `opf`, which is at `package` in the archive.
fn parse_package(opf: &str, package: &str) -> anyhow::Result<Epub> {
    let mut r = Reading::default();
    let mut epub = Epub {
        package: package.to_owned(),
        ..Epub::default()
    };
    let mut in_metadata = false;
    xml::walk(opf, |item, _| match item {
        Item::Open(e) => match e.name.as_str() {
            "metadata" => in_metadata = true,
            "item" => {
                if let (Some(id), Some(href)) = (e.attribute("id"), e.attribute("href"))
                    && let Some(path) = resolve(package, href)
                {
                    r.manifest.insert(
                        id.to_owned(),
                        ManifestItem {
                            path,
                            media_type: e.attribute("media-type").unwrap_or_default().to_owned(),
                            properties: e.attribute("properties").unwrap_or_default().to_owned(),
                        },
                    );
                }
            }
            "spine" => {
                r.spine_direction = e.attribute("page-progression-direction").map(str::to_owned);
            }
            "meta" if in_metadata => {
                match (e.attribute("name"), e.attribute("content")) {
                    (Some("cover"), Some(id)) => r.cover_id = Some(id.to_owned()),
                    (Some("calibre:series"), Some(series)) => {
                        r.calibre_series = Some(series.to_owned());
                    }
                    (Some("calibre:series_index"), Some(index)) => {
                        r.calibre_index = Some(index.to_owned());
                    }
                    _ => {}
                }
                r.open = Some(e);
                r.text.clear();
            }
            _ if in_metadata => {
                r.open = Some(e);
                r.text.clear();
            }
            _ => {}
        },
        Item::Text(t) => {
            if r.open.is_some() && r.text.len() < 64 * 1024 {
                r.text.push_str(&t);
            }
        }
        Item::Close(name) => {
            if name == "metadata" {
                in_metadata = false;
            }
            if let Some(e) = r.open.take_if(|e| e.name == name) {
                let text = r.text.split_whitespace().collect::<Vec<_>>().join(" ");
                r.text.clear();
                field(&mut r, &e, text);
            }
        }
    })?;
    finish(r, &mut epub);
    Ok(epub)
}

/// Takes in one metadata element `e` holding `text`.
fn field(r: &mut Reading, e: &xml::Element, text: String) {
    if text.is_empty() {
        return;
    }
    let id = e.attribute("id").map(str::to_owned);
    match e.name.as_str() {
        "title" => r.titles.push((id, text)),
        "creator" | "contributor" => {
            let role = e.attribute("role").and_then(Role::from_marc);
            r.creators.push((id, role, e.name == "creator", text));
        }
        "identifier" => {
            let scheme = e.attribute("scheme").map(str::to_ascii_lowercase);
            let value = match scheme.as_deref() {
                Some("isbn") => format!("isbn:{text}"),
                _ => text,
            };
            r.identifiers.push((id, value));
        }
        "date" => r
            .dates
            .push((e.attribute("event").map(str::to_owned), text)),
        name @ ("language" | "publisher" | "description" | "subject") => {
            r.fields.push((name.to_owned(), text));
        }
        "meta" => {
            let Some(property) = e.attribute("property") else {
                return;
            };
            match e.attribute("refines").and_then(|t| t.strip_prefix('#')) {
                Some(target) => r
                    .refines
                    .entry(target.to_owned())
                    .or_default()
                    .push((property.to_owned(), text)),
                None if property == "belongs-to-collection" => r.collections.push((id, text)),
                None => {}
            }
        }
        _ => {}
    }
}

/// Puts what was read together into `epub`.
fn finish(r: Reading, epub: &mut Epub) {
    let refined = |id: &Option<String>, property: &str| -> Option<String> {
        r.refines
            .get(id.as_deref()?)?
            .iter()
            .find(|(p, _)| p == property)
            .map(|(_, v)| v.clone())
    };
    let plain = |name: &str| -> Vec<String> {
        r.fields
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    };
    epub.title = r
        .titles
        .iter()
        .find(|(id, _)| refined(id, "title-type").as_deref() == Some("main"))
        .or_else(|| r.titles.first())
        .map(|(_, t)| t.clone());
    for (id, role, creator, name) in &r.creators {
        let role = role.or_else(|| refined(id, "role").as_deref().and_then(Role::from_marc));
        match (role, creator) {
            (Some(role), _) => epub.creators.push((role, name.clone())),
            (None, true) => epub.creators.push((Role::Author, name.clone())),
            (None, false) => {}
        }
    }
    epub.isbn = r.identifiers.iter().find_map(|(_, v)| naming::isbn13(v));
    epub.language = plain("language").into_iter().next();
    epub.publisher = plain("publisher").into_iter().next();
    epub.description = plain("description").into_iter().next().map(|d| {
        let text = xml::plain(&d);
        text.chars().take(LONGEST_DESCRIPTION).collect()
    });
    epub.subjects = plain("subject").into_iter().take(MOST_SUBJECTS).collect();
    epub.published = r
        .dates
        .iter()
        .find(|(event, _)| event.as_deref() == Some("publication"))
        .or_else(|| r.dates.first())
        .map(|(_, d)| d.chars().take(10).collect());
    // EPUB 3's series collection first, then Calibre's.
    let collection = r
        .collections
        .iter()
        .find(|(id, _)| refined(id, "collection-type").is_none_or(|t| t == "series"));
    (epub.series, epub.series_number) = match collection {
        Some((id, name)) => (
            Some(name.clone()),
            refined(id, "group-position").and_then(|p| naming::Number::parse(&p)),
        ),
        None => (
            r.calibre_series.clone(),
            r.calibre_index.as_deref().and_then(naming::Number::parse),
        ),
    };
    epub.direction = match r.spine_direction.as_deref() {
        Some("rtl") => Some(Direction::RightToLeft),
        Some("ltr") => Some(Direction::LeftToRight),
        _ => None,
    };
    let is_image = |item: &&ManifestItem| item.media_type.starts_with("image/");
    epub.cover = r
        .manifest
        .values()
        .find(|item| {
            item.properties
                .split_whitespace()
                .any(|p| p == "cover-image")
        })
        .or_else(|| r.cover_id.as_ref().and_then(|id| r.manifest.get(id)))
        .or_else(|| {
            ["cover-image", "cover", "coverimage"]
                .iter()
                .find_map(|id| r.manifest.get(*id))
        })
        .filter(is_image)
        .map(|item| item.path.clone());
}

#[cfg(any(test, feature = "fuzzing"))]
pub(crate) mod testing {
    use std::path::Path;

    use crate::books::archive::testing::zip;

    /// Writes an EPUB at `path` whose package's `<metadata>` holds `metadata`, with one chapter
    /// and a cover image, plus `extra` files.
    pub(crate) fn epub(path: &Path, metadata: &str, extra: &[(&str, &[u8])]) {
        let opf = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">{metadata}</metadata>
  <manifest>
    <item id="c1" href="text/c1.xhtml" media-type="application/xhtml+xml"/>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="img" href="images/cover%20art.png" media-type="image/png" properties="cover-image"/>
  </manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
        );
        let mut files: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            (
                "META-INF/container.xml",
                br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
            ),
            ("OEBPS/content.opf", opf.as_bytes()),
            (
                "OEBPS/text/c1.xhtml",
                br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>One</h1><p>It began.</p></body></html>"#,
            ),
            ("OEBPS/images/cover art.png", b"not really a png"),
        ];
        files.extend_from_slice(extra);
        zip(path, &files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPUB3: &str = r##"
        <dc:title id="t1">Dune</dc:title>
        <meta refines="#t1" property="title-type">main</meta>
        <dc:title id="t2">Book One</dc:title>
        <dc:creator id="a1">Frank Herbert</dc:creator>
        <meta refines="#a1" property="role" scheme="marc:relators">aut</meta>
        <dc:contributor id="t">Michel Demuth</dc:contributor>
        <meta refines="#t" property="role" scheme="marc:relators">trl</meta>
        <dc:contributor>calibre</dc:contributor>
        <dc:identifier id="id">urn:isbn:978-0-441-17271-9</dc:identifier>
        <dc:language>en</dc:language>
        <dc:publisher>Ace</dc:publisher>
        <dc:date>1965-08-01T00:00:00Z</dc:date>
        <dc:description>&lt;p&gt;A desert &lt;b&gt;planet&lt;/b&gt;.&lt;/p&gt;</dc:description>
        <dc:subject>Science fiction</dc:subject>
        <meta property="belongs-to-collection" id="c">Dune Saga</meta>
        <meta refines="#c" property="collection-type">series</meta>
        <meta refines="#c" property="group-position">1</meta>"##;

    #[test]
    fn reads_an_epub3s_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dune.epub");
        testing::epub(&path, EPUB3, &[]);
        let epub = read(&path).unwrap();
        assert_eq!(epub.package, "OEBPS/content.opf");
        assert_eq!(epub.title.as_deref(), Some("Dune"));
        assert_eq!(
            epub.creators,
            [
                (Role::Author, "Frank Herbert".to_owned()),
                (Role::Translator, "Michel Demuth".to_owned())
            ]
        );
        assert_eq!(epub.isbn.as_deref(), Some("9780441172719"));
        assert_eq!(epub.language.as_deref(), Some("en"));
        assert_eq!(epub.publisher.as_deref(), Some("Ace"));
        assert_eq!(epub.published.as_deref(), Some("1965-08-01"));
        assert_eq!(epub.description.as_deref(), Some("A desert planet."));
        assert_eq!(epub.subjects, ["Science fiction"]);
        assert_eq!(epub.series.as_deref(), Some("Dune Saga"));
        assert_eq!(epub.series_number.map(|n| n.text).as_deref(), Some("1"));
        assert_eq!(epub.cover.as_deref(), Some("OEBPS/images/cover art.png"));
        assert!(!epub.drm);
    }

    #[test]
    fn reads_an_epub2s_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.epub");
        testing::epub(
            &path,
            r#"<dc:title>Persuasion</dc:title>
               <dc:creator opf:role="aut" opf:file-as="Austen, Jane">Jane Austen</dc:creator>
               <dc:creator opf:role="ill">Hugh Thomson</dc:creator>
               <dc:identifier opf:scheme="ISBN">0441172717</dc:identifier>
               <dc:date opf:event="creation">2001</dc:date>
               <dc:date opf:event="publication">1817</dc:date>
               <meta name="calibre:series" content="Novels"/>
               <meta name="calibre:series_index" content="6.0"/>"#,
            &[],
        );
        let epub = read(&path).unwrap();
        assert_eq!(epub.title.as_deref(), Some("Persuasion"));
        assert_eq!(
            epub.creators,
            [
                (Role::Author, "Jane Austen".to_owned()),
                (Role::Illustrator, "Hugh Thomson".to_owned())
            ]
        );
        assert_eq!(epub.isbn.as_deref(), Some("9780441172719"));
        assert_eq!(epub.published.as_deref(), Some("1817"));
        assert_eq!(epub.series.as_deref(), Some("Novels"));
        assert_eq!(epub.series_number.map(|n| n.text).as_deref(), Some("6"));
    }

    #[test]
    fn tells_copy_protection_from_font_obfuscation() {
        let dir = tempfile::tempdir().unwrap();
        let encryption = |algorithm: &str| {
            format!(
                r##"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="{algorithm}"/><enc:CipherData><enc:CipherReference URI="OEBPS/text/c1.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>"##
            )
        };
        let fonts = encryption("http://www.idpf.org/2008/embedding");
        let aes = encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc");
        type Case<'a> = (&'a str, Vec<(&'a str, &'a [u8])>, bool);
        let cases: [Case; 4] = [
            (
                "fonts",
                vec![("META-INF/encryption.xml", fonts.as_bytes())],
                false,
            ),
            (
                "aes",
                vec![("META-INF/encryption.xml", aes.as_bytes())],
                true,
            ),
            ("adobe", vec![("META-INF/rights.xml", b"<rights/>")], true),
            ("lcp", vec![("META-INF/license.lcpl", b"{}")], true),
        ];
        for (name, extra, drm) in cases {
            let path = dir.path().join(format!("{name}.epub"));
            testing::epub(&path, "<dc:title>T</dc:title>", &extra);
            assert_eq!(read(&path).unwrap().drm, drm, "{name}");
        }
    }

    #[test]
    fn hrefs_never_leave_the_archive() {
        assert_eq!(
            resolve("OEBPS/content.opf", "text/c%201.xhtml#x").as_deref(),
            Some("OEBPS/text/c 1.xhtml")
        );
        assert_eq!(
            resolve("OEBPS/text/c1.xhtml", "../images/a.png").as_deref(),
            Some("OEBPS/images/a.png")
        );
        assert_eq!(
            resolve("OEBPS/text/c1.xhtml", "/OEBPS/a.png").as_deref(),
            Some("OEBPS/a.png")
        );
        assert_eq!(resolve("OEBPS/content.opf", "../../etc/passwd"), None);
        assert_eq!(resolve("OEBPS/content.opf", "%2e%2e/%2e%2e/x"), None);
        assert_eq!(
            resolve("OEBPS/content.opf", "https://example.com/a.png"),
            None
        );
        assert_eq!(resolve("OEBPS/content.opf", "#top"), None);
        assert_eq!(resolve("", "content.opf").as_deref(), Some("content.opf"));
    }

    #[test]
    fn a_file_that_isnt_an_epub_fails_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.epub");
        std::fs::write(&path, b"plain text").unwrap();
        assert!(read(&path).is_err());
        crate::books::archive::testing::zip(&path, &[("mimetype", b"application/epub+zip")]);
        let err = read(&path).unwrap_err();
        assert!(format!("{err:#}").contains("container"), "{err:#}");
    }
}
