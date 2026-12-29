//! A chapter's blocks as the reader apps are given them, so that a block's place in its chapter
//! means the same wherever it's kept: an image the book doesn't list, doesn't hold or that
//! can't be drawn is left out, and a chapter past what's served is cut.

use super::archive::Archive;
use super::blocks::{self, Block};
use super::contents::Layout;
use super::epub::MOST_XML;
use crate::library::books::{MOST_PAGE_BYTES, MOST_PIXELS};

/// Most blocks a chapter is served with: past it, the rest is cut.
pub const MOST_BLOCKS: usize = 20_000;
/// Most bytes of text a chapter is served with: past it, the rest is cut.
const MOST_TEXT: usize = 8 << 20;
/// Bytes of an image read for its size, before reading it whole.
const HEAD_BYTES: u64 = 256 << 10;

/// One block, as it's served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Heading(String),
    Paragraph(String),
    Break,
    /// An image: its place in [`Layout::images`] and its own size.
    Image {
        index: usize,
        width: u32,
        height: u32,
    },
}

/// An image's size, when its header gives one and it isn't too large to draw.
pub fn drawable(image: &[u8]) -> Option<(u32, u32)> {
    let size = imagesize::blob_size(image).ok()?;
    let (width, height) = (
        u32::try_from(size.width).ok()?,
        u32::try_from(size.height).ok()?,
    );
    (width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MOST_PIXELS)
        .then_some((width, height))
}

/// Whether `err` is the archive giving out, which ends the reading rather than one image.
fn gave_out(err: &anyhow::Error) -> bool {
    format!("{err:#}").contains("unpacks to more")
}

/// The blocks of the documents `parts` of an open book, and whether they were cut at
/// [`MOST_BLOCKS`] or [`MOST_TEXT`].
///
/// # Errors
///
/// When a document can't be read, or the archive gives out.
pub fn chapter(
    archive: &mut Archive,
    layout: &Layout,
    parts: &[String],
) -> anyhow::Result<(Vec<Shown>, bool)> {
    let mut out = Vec::new();
    let mut text = 0usize;
    for part in parts {
        let xhtml = super::xml::text(&archive.read(part, MOST_XML)?);
        for block in blocks::blocks(&xhtml, part)? {
            if out.len() >= MOST_BLOCKS || text > MOST_TEXT {
                return Ok((out, true));
            }
            out.push(match block {
                Block::Heading(x) => {
                    text += x.len();
                    Shown::Heading(x)
                }
                Block::Paragraph(x) => {
                    text += x.len();
                    Shown::Paragraph(x)
                }
                Block::Break => Shown::Break,
                Block::Image(name) => {
                    let Some(index) = layout.image(&name) else {
                        continue;
                    };
                    let mut head = match archive.read_start(&name, HEAD_BYTES) {
                        Ok(head) => head,
                        Err(err) if gave_out(&err) => return Err(err),
                        Err(_) => continue,
                    };
                    if imagesize::blob_size(&head).is_err() {
                        head = match archive.read(&name, MOST_PAGE_BYTES) {
                            Ok(whole) => whole,
                            Err(err) if gave_out(&err) => return Err(err),
                            Err(_) => continue,
                        };
                    }
                    let Some((width, height)) = drawable(&head) else {
                        continue;
                    };
                    Shown::Image {
                        index,
                        width,
                        height,
                    }
                }
            });
        }
    }
    Ok((out, false))
}
