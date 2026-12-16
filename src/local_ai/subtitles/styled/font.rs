//! The typeface machine-made subtitles are drawn in: Source Sans 3 Semibold 3.052 (SIL Open
//! Font License 1.1, with the Reserved Font Name "Source"), as Adobe's release ships it
//! (`TTF/SourceSans3-Semibold.ttf` at the tag `3.052R` of adobe-fonts/source-sans), unchanged,
//! with the licence it ships with. Which letters it has and how wide each is are read from its
//! own tables, so lines are measured in the font they're drawn in.

use std::sync::LazyLock;

/// The font's bytes.
pub const FONT: &[u8] = include_bytes!("SourceSans3-Semibold.ttf");

/// Its licence, as the release ships it.
pub const LICENCE: &str = include_str!("SourceSans3-LICENSE.md");

/// The name it's offered under.
pub const FILE_NAME: &str = "SourceSans3-Semibold.ttf";

/// Its family name, as a script's style names it.
pub const FAMILY: &str = "Source Sans 3 Semibold";

/// What lines are measured with: which glyph each character has, and each glyph's advance.
struct Metrics {
    /// Ranges of characters, each from its first glyph on: (first, last, first glyph).
    groups: Vec<(u32, u32, u32)>,
    /// Each glyph's advance, in font units; glyphs past the end have the last one's.
    advances: Vec<u16>,
    /// The font's height in font units, ascent and descent together (OS/2's Windows
    /// metrics), which renderers of ASS fit to a style's font size.
    height: u32,
}

static METRICS: LazyLock<Option<Metrics>> = LazyLock::new(|| Metrics::read(FONT));

/// Whether the font has a letter for `c`.
pub fn has(c: char) -> bool {
    METRICS.as_ref().is_some_and(|m| m.glyph(c).is_some())
}

/// How wide `text` is at font size `size`, in the units of `size`; None when the font has no
/// letter for one of its characters.
pub fn width(text: impl IntoIterator<Item = char>, size: f64) -> Option<f64> {
    let metrics = METRICS.as_ref()?;
    let mut units = 0u64;
    for c in text {
        units += u64::from(metrics.advance(metrics.glyph(c)?));
    }
    // A line's width in font units is far below 2^52, so it's exact as a float.
    Some(units as f64 * size / f64::from(metrics.height))
}

impl Metrics {
    /// The tables of the TrueType font `font`; None when one is missing or cut short.
    fn read(font: &[u8]) -> Option<Self> {
        let hhea = table(font, b"hhea")?;
        let hmtx = table(font, b"hmtx")?;
        let os2 = table(font, b"OS/2")?;
        let long_metrics = usize::from(u16_at(hhea, 34)?);
        let advances = (0..long_metrics)
            .map(|i| u16_at(hmtx, i * 4))
            .collect::<Option<Vec<_>>>()?;
        let height = u32::from(u16_at(os2, 74)?) + u32::from(u16_at(os2, 76)?);
        if advances.is_empty() || height == 0 {
            return None;
        }
        Some(Self {
            groups: unicode_groups(table(font, b"cmap")?)?,
            advances,
            height,
        })
    }

    fn glyph(&self, c: char) -> Option<u32> {
        let c = u32::from(c);
        let at = self.groups.partition_point(|&(_, last, _)| last < c);
        let &(first, _, glyph) = self.groups.get(at).filter(|g| g.0 <= c)?;
        // Glyph 0 is the font's "missing letter" box.
        Some(glyph + (c - first)).filter(|&g| g != 0)
    }

    fn advance(&self, glyph: u32) -> u16 {
        let last = self.advances.len() - 1;
        let at = usize::try_from(glyph).map_or(last, |g| g.min(last));
        self.advances[at]
    }
}

/// The groups of the font's full-Unicode character map (Windows, UCS-4, format 12).
fn unicode_groups(cmap: &[u8]) -> Option<Vec<(u32, u32, u32)>> {
    let subtables = usize::from(u16_at(cmap, 2)?);
    let offset = (0..subtables).find_map(|i| {
        let record = 4 + i * 8;
        (u16_at(cmap, record)? == 3 && u16_at(cmap, record + 2)? == 10)
            .then(|| u32_at(cmap, record + 4))
            .flatten()
    })?;
    let subtable = cmap.get(usize::try_from(offset).ok()?..)?;
    if u16_at(subtable, 0)? != 12 {
        return None;
    }
    let count = usize::try_from(u32_at(subtable, 12)?).ok()?;
    (0..count)
        .map(|i| {
            let at = 16 + i * 12;
            Some((
                u32_at(subtable, at)?,
                u32_at(subtable, at + 4)?,
                u32_at(subtable, at + 8)?,
            ))
        })
        .collect()
}

/// The table tagged `tag` in the font's table directory.
fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize::from(u16_at(font, 4)?);
    (0..count).find_map(|i| {
        let record = 12 + i * 16;
        if font.get(record..record + 4)? != tag {
            return None;
        }
        let start = usize::try_from(u32_at(font, record + 8)?).ok()?;
        let length = usize::try_from(u32_at(font, record + 12)?).ok()?;
        font.get(start..start.checked_add(length)?)
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
