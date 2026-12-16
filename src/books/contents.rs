//! An EPUB's contents as the reader apps read it: its reading order (the spine), its table of
//! contents (EPUB 3's nav document, else EPUB 2's NCX), the images it lists, and its chapters.
//! A chapter starts at each document the table of contents points to and takes in the
//! documents after it, so a chapter split over several files reads as one; a book without a
//! table of contents starts one at each document with a heading. Everything is read through
//! the capped archive and XML readers, and a copy-protected book isn't opened at all.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, bail};

use super::archive::Archive;
use super::blocks::{self, Block};
use super::epub::{self, MOST_XML};
use super::xml::{self, Item};

/// Most documents a reading order may list.
const MOST_PARTS: usize = 5_000;
/// Most items a package's manifest may list: past it, the rest are left out.
pub(crate) const MOST_ITEMS: usize = 10_000;
/// Most text a chapter gathers from its documents, in bytes of XHTML: past it, the next
/// document starts a chapter of its own (under the same title).
const MOST_CHAPTER_BYTES: usize = 16 << 20;
/// Longest a chapter's title is kept.
pub(crate) const LONGEST_TITLE: usize = 120;
/// Images the apps can be served, drawn as JPEG.
const IMAGE_TYPES: &[&str] = &["image/jpeg", "image/png", "image/gif", "image/webp"];

/// Where things are in an EPUB.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    /// The documents in reading order, as paths in the archive.
    pub spine: Vec<String>,
    /// The images its package lists, in its order: a served image is named by its place here.
    pub images: Vec<String>,
    /// Each image's place in `images`, by its path.
    image_places: HashMap<String, usize>,
    nav: Option<String>,
    ncx: Option<String>,
}

/// One chapter: its title (None for what comes before the first, untitled), the documents it
/// spans, and its words and images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub title: Option<String>,
    pub parts: Vec<String>,
    pub words: u64,
    pub images: u64,
}

/// Opens the EPUB at `path` and reads where things are in it.
///
/// # Errors
///
/// When it can't be read as an EPUB, or it's copy protected: such a book is never opened.
pub fn open(path: &Path) -> anyhow::Result<(Archive, Layout)> {
    let mut archive = Archive::open(path)?;
    if epub::protected(&mut archive)? {
        bail!("the book is copy protected");
    }
    let container = xml::text(
        &archive
            .read("META-INF/container.xml", MOST_XML)
            .context("no META-INF/container.xml; is it an EPUB?")?,
    );
    let package = epub::package_path(&container)?;
    let opf = xml::text(&archive.read(&package, MOST_XML)?);
    let layout = layout(&opf, &package)?;
    Ok((archive, layout))
}

/// Reads the package document `opf`, at `package` in the archive, for where things are.
fn layout(opf: &str, package: &str) -> anyhow::Result<Layout> {
    // Each item's path, media type and properties, by id; and the ids in their order.
    let mut items: HashMap<String, (String, String, String)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut spine: Vec<String> = Vec::new();
    let mut ncx_id = None;
    xml::walk(opf, |item, _| {
        let Item::Open(e) = item else { return };
        match e.name.as_str() {
            "item" if order.len() < MOST_ITEMS => {
                if let (Some(id), Some(href)) = (e.attribute("id"), e.attribute("href"))
                    && let Some(path) = epub::resolve(package, href)
                    && !items.contains_key(id)
                {
                    order.push(id.to_owned());
                    items.insert(
                        id.to_owned(),
                        (
                            path,
                            e.attribute("media-type").unwrap_or_default().to_owned(),
                            e.attribute("properties").unwrap_or_default().to_owned(),
                        ),
                    );
                }
            }
            "spine" => ncx_id = e.attribute("toc").map(str::to_owned),
            "itemref" if spine.len() < MOST_PARTS => {
                if let Some(id) = e.attribute("idref") {
                    spine.push(id.to_owned());
                }
            }
            _ => {}
        }
    })?;
    let mut layout = Layout::default();
    let mut in_spine = HashSet::new();
    for id in &spine {
        if let Some((path, kind, _)) = items.get(id)
            && kind == "application/xhtml+xml"
            && in_spine.insert(path.as_str())
        {
            layout.spine.push(path.clone());
        }
    }
    for id in &order {
        let (path, kind, properties) = &items[id];
        if IMAGE_TYPES.contains(&kind.as_str()) && !layout.image_places.contains_key(path) {
            layout
                .image_places
                .insert(path.clone(), layout.images.len());
            layout.images.push(path.clone());
        }
        if layout.nav.is_none() && properties.split_whitespace().any(|p| p == "nav") {
            layout.nav = Some(path.clone());
        }
        if layout.ncx.is_none() && kind == "application/x-dtbncx+xml" {
            layout.ncx = Some(path.clone());
        }
    }
    if let Some((path, ..)) = ncx_id.and_then(|id| items.get(&id)) {
        layout.ncx = Some(path.clone());
    }
    Ok(layout)
}

impl Layout {
    /// The place in [`Layout::images`] of the image at `path`, when the package lists it.
    pub fn image(&self, path: &str) -> Option<usize> {
        self.image_places.get(path).copied()
    }
}

/// The table of contents' titles by the document each points to (the first title for each);
/// empty when the book has none or it can't be read.
fn titles(archive: &mut Archive, layout: &Layout) -> HashMap<String, String> {
    let mut titles = HashMap::new();
    let read = |archive: &mut Archive, path: &str| -> Option<String> {
        Some(xml::text(&archive.read(path, MOST_XML).ok()?))
    };
    if let Some(nav) = &layout.nav
        && let Some(doc) = read(archive, nav)
    {
        // The `<nav>` that's the table of contents (or the first, when none says), its links.
        let (mut in_toc, mut done, mut link): (Option<usize>, bool, Option<(String, String)>) =
            (None, false, None);
        let walked = xml::walk(&doc, |item, depth| match item {
            Item::Open(e) if e.name == "nav" && in_toc.is_none() && !done => {
                let kind = e.attribute("type").unwrap_or("toc");
                if kind.split_whitespace().any(|t| t == "toc") {
                    in_toc = Some(depth);
                }
            }
            Item::Open(e) if e.name == "a" && in_toc.is_some() => {
                link = e.attribute("href").map(|h| (h.to_owned(), String::new()));
            }
            Item::Text(t) => {
                if let Some((_, text)) = &mut link
                    && text.len() < 4096
                {
                    text.push_str(&t);
                }
            }
            Item::Close(name) if name == "a" => {
                if let Some((href, text)) = link.take() {
                    add(&mut titles, nav, &href, &text);
                }
            }
            Item::Close(name) if name == "nav" && in_toc == Some(depth) => {
                in_toc = None;
                done = true;
            }
            _ => {}
        });
        if walked.is_ok() && !titles.is_empty() {
            return titles;
        }
        titles.clear();
    }
    if let Some(ncx) = &layout.ncx
        && let Some(doc) = read(archive, ncx)
    {
        // Each navPoint's label comes before its content's address.
        let (mut label, mut in_text) = (String::new(), false);
        let walked = xml::walk(&doc, |item, _| match item {
            Item::Open(e) if e.name == "navLabel" => label.clear(),
            Item::Open(e) if e.name == "text" => in_text = true,
            Item::Close(name) if name == "text" => in_text = false,
            Item::Text(t) if in_text && label.len() < 4096 => label.push_str(&t),
            Item::Open(e) if e.name == "content" => {
                if let Some(src) = e.attribute("src") {
                    add(&mut titles, ncx, src, &label);
                }
            }
            _ => {}
        });
        if walked.is_err() {
            titles.clear();
        }
    }
    titles
}

/// Notes `title` for the document `href` (relative to `base`) points to, unless it has one.
fn add(titles: &mut HashMap<String, String>, base: &str, href: &str, title: &str) {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(path) = epub::resolve(base, href)
        && !title.is_empty()
    {
        titles.entry(path).or_insert(title);
    }
}

/// The book's chapters, read from its documents: a document that can't be read or holds no
/// text or image is left out, as the apps would show nothing for it.
///
/// # Errors
///
/// When the archive gives out (it unpacks to more than is allowed).
pub fn chapters(archive: &mut Archive, layout: &Layout) -> anyhow::Result<Vec<Chapter>> {
    let titles = titles(archive, layout);
    let mut chapters: Vec<(Chapter, usize)> = Vec::new();
    for path in &layout.spine {
        let bytes = match archive.read(path, MOST_XML) {
            Ok(bytes) => bytes,
            Err(err) if format!("{err:#}").contains("unpacks to more") => return Err(err),
            Err(_) => continue,
        };
        let Ok(blocks) = blocks::blocks(&xml::text(&bytes), path) else {
            continue;
        };
        if blocks.is_empty() {
            continue;
        }
        let words = blocks.iter().map(Block::words).sum::<usize>() as u64;
        let images = blocks
            .iter()
            .filter(|b| matches!(b, Block::Image(_)))
            .count() as u64;
        let heading = blocks.iter().find_map(|b| match b {
            Block::Heading(text) => Some(blocks::plain_title(text, LONGEST_TITLE)),
            _ => None,
        });
        let listed = titles
            .get(path)
            .map(|t| blocks::plain_title(t, LONGEST_TITLE));
        let joins = listed.is_none() && (!titles.is_empty() || heading.is_none());
        match chapters.last_mut() {
            Some((last, size)) if joins && *size + bytes.len() <= MOST_CHAPTER_BYTES => {
                last.parts.push(path.clone());
                last.words += words;
                last.images += images;
                *size += bytes.len();
            }
            last => {
                let title = listed.or(heading).or_else(|| {
                    // Too long to join: carries on under the same title.
                    last.filter(|_| joins).and_then(|(c, _)| c.title.clone())
                });
                chapters.push((
                    Chapter {
                        title,
                        parts: vec![path.clone()],
                        words,
                        images,
                    },
                    bytes.len(),
                ));
            }
        }
    }
    Ok(chapters.into_iter().map(|(c, _)| c).collect())
}

#[cfg(test)]
mod tests;
