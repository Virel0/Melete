//! Finding a comic page's panels, in the order they're read, by its gutters: the straight empty
//! bands between panels, white or black. The page is cut along the bands that cross it whole,
//! then each piece along those that cross it, until no piece has one. A page without clear
//! gutters (art running over them, no borders) has no panels here and is read whole, as is one
//! whose cut would leave much of its art out: nothing on a page is ever skipped.

use image::GrayImage;

/// Which way a comic reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    LeftToRight,
    RightToLeft,
}

/// A panel's place on the page, in the page's own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Panel {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Panel {
    /// The panel's place on the same page at another size: never past its edges.
    pub fn scaled(self, from: (u32, u32), to: (u32, u32)) -> Self {
        let place = |at: u32, from: u32, to: u32| {
            let scaled = (u64::from(at) * u64::from(to) + u64::from(from) / 2) / u64::from(from);
            u32::try_from(scaled).unwrap_or(to).min(to)
        };
        let (x, y) = (place(self.x, from.0, to.0), place(self.y, from.1, to.1));
        Self {
            x,
            y,
            width: place(self.x + self.width, from.0, to.0) - x,
            height: place(self.y + self.height, from.1, to.1) - y,
        }
    }
}

/// How far from the gutters' shade a pixel may be and still be empty: a JPEG's noise.
const NOISE: u8 = 55;
/// The lightest a page's black margin may be, and the darkest its white one.
const BLACK: u8 = 60;
const WHITE: u8 = 195;
/// Most panels a page is cut into: more is a texture read as gutters.
const MOST: usize = 24;
/// How deep cutting goes.
const DEEPEST: usize = 8;

/// A piece of the page, its right and bottom edges past its last pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Piece {
    fn width(self) -> usize {
        self.right - self.left
    }

    fn height(self) -> usize {
        self.bottom - self.top
    }

    fn area(self) -> usize {
        self.width() * self.height()
    }

    /// The smallest piece holding both.
    fn with(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// How far apart two pieces are, along the farther axis; 0 when they touch.
    fn gap(self, other: Self) -> usize {
        let apart =
            |a: usize, b: usize, c: usize, d: usize| c.saturating_sub(b).max(a.saturating_sub(d));
        apart(self.left, self.right, other.left, other.right).max(apart(
            self.top,
            self.bottom,
            other.top,
            other.bottom,
        ))
    }
}

/// How many pixels hold ink in any piece of a page, counted once (a summed-area table).
struct Ink {
    width: usize,
    height: usize,
    sums: Vec<u32>,
}

impl Ink {
    /// The ink of a page whose gutters are of `shade`.
    fn of(page: &GrayImage, shade: u8) -> Self {
        let (width, height) = (page.width() as usize, page.height() as usize);
        let mut sums = vec![0u32; (width + 1) * (height + 1)];
        for (y, row) in page.rows().enumerate() {
            let mut line = 0;
            for (x, pixel) in row.enumerate() {
                line += u32::from(pixel.0[0].abs_diff(shade) > NOISE);
                sums[(y + 1) * (width + 1) + x + 1] = sums[y * (width + 1) + x + 1] + line;
            }
        }
        Self {
            width,
            height,
            sums,
        }
    }

    fn within(&self, piece: Piece) -> usize {
        let at = |x: usize, y: usize| self.sums[y * (self.width + 1) + x];
        (at(piece.right, piece.bottom) + at(piece.left, piece.top)
            - at(piece.left, piece.bottom)
            - at(piece.right, piece.top)) as usize
    }
}

/// The shade of a page's margin, when it's white or black: the middle one along its edges.
fn margin(page: &GrayImage) -> Option<u8> {
    let (width, height) = page.dimensions();
    let mut shades: Vec<u8> = (0..width)
        .flat_map(|x| [(x, 0), (x, height - 1)])
        .chain((0..height).flat_map(|y| [(0, y), (width - 1, y)]))
        .map(|(x, y)| page.get_pixel(x, y).0[0])
        .collect();
    shades.sort_unstable();
    let middle = shades[shades.len() / 2];
    (middle <= BLACK || middle >= WHITE).then_some(middle)
}

/// The rows or columns of a piece, seen as lines across it.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    Rows,
    Columns,
}

impl Lines {
    /// The lines from `from` to `to` of `piece`.
    fn part(self, piece: Piece, from: usize, to: usize) -> Piece {
        match self {
            Self::Rows => Piece {
                top: from,
                bottom: to,
                ..piece
            },
            Self::Columns => Piece {
                left: from,
                right: to,
                ..piece
            },
        }
    }

    fn span(self, piece: Piece) -> (usize, usize) {
        match self {
            Self::Rows => (piece.top, piece.bottom),
            Self::Columns => (piece.left, piece.right),
        }
    }

    fn across(self) -> Self {
        match self {
            Self::Rows => Self::Columns,
            Self::Columns => Self::Rows,
        }
    }

    /// Whether line `at` crosses `piece` empty: hardly any ink (a speech bubble's outline may
    /// run over a gutter), and none at its two ends, where a panel's own borders would be.
    fn empty(self, ink: &Ink, piece: Piece, at: usize) -> bool {
        let line = self.part(piece, at, at + 1);
        let (first, last) = self.across().span(line);
        let length = last - first;
        let end = (length / 60).max(2).min(length);
        let ends = [
            self.across().part(line, first, first + end),
            self.across().part(line, last - end, last),
        ];
        ink.within(line) * 70 <= length && ends.iter().all(|e| ink.within(*e) == 0)
    }

    /// Whether line `at` of `piece` is mostly ink, as a panel's border is.
    fn border(self, ink: &Ink, piece: Piece, at: usize) -> bool {
        let line = self.part(piece, at, at + 1);
        ink.within(line) * 10 >= line.area() * 7
    }

    /// Whether the empty band from `from` to `to` is a gutter: wide enough by itself, or narrow
    /// with a panel's border along both sides.
    fn gutter(self, ink: &Ink, piece: Piece, (from, to): (usize, usize), gutter: usize) -> bool {
        let (first, last) = self.span(piece);
        let beside =
            |mut lines: std::ops::Range<usize>| lines.any(|at| self.border(ink, piece, at));
        to - from >= gutter
            || (to - from >= 2
                && beside(from.saturating_sub(4).max(first)..from)
                && beside(to..(to + 4).min(last)))
    }

    /// `piece` cut along every gutter across it, `gutter` lines wide or between two borders.
    fn cut(self, ink: &Ink, piece: Piece, gutter: usize) -> Vec<Piece> {
        let (first, last) = self.span(piece);
        let (mut parts, mut start, mut blank) = (Vec::new(), first, 0);
        for at in first..last {
            if self.empty(ink, piece, at) {
                blank += 1;
                continue;
            }
            if at - blank > start && self.gutter(ink, piece, (at - blank, at), gutter) {
                parts.push(self.part(piece, start, at - blank));
                start = at;
            }
            blank = 0;
        }
        parts.push(self.part(piece, start, last));
        parts
    }
}

/// A piece without the empty lines around it; None when it's all empty.
fn trimmed(ink: &Ink, mut piece: Piece) -> Option<Piece> {
    // Specks of a scan's dust don't hold an edge out.
    let blank = |lines: Lines, piece: Piece, at: usize| {
        let line = lines.part(piece, at, at + 1);
        ink.within(line) * 200 <= line.area()
    };
    for lines in [Lines::Rows, Lines::Columns, Lines::Rows] {
        let (first, last) = lines.span(piece);
        let from = (first..last).find(|&at| !blank(lines, piece, at))?;
        let to = (from..last).rev().find(|&at| !blank(lines, piece, at))?;
        piece = lines.part(piece, from, to + 1);
    }
    Some(piece)
}

/// What cutting a page needs.
struct Cutter<'a> {
    ink: &'a Ink,
    reading: Reading,
    /// How wide an empty band is a gutter whatever is beside it, in pixels.
    gutter: usize,
}

impl Cutter<'_> {
    /// Adds the panels of `piece` to `found`, in reading order: rows first, then columns.
    fn read(&self, piece: Piece, depth: usize, found: &mut Vec<Piece>) {
        let Some(piece) = trimmed(self.ink, piece) else {
            return;
        };
        if depth < DEEPEST {
            for lines in [Lines::Rows, Lines::Columns] {
                let mut parts = lines.cut(self.ink, piece, self.gutter);
                if parts.len() < 2 {
                    continue;
                }
                if lines == Lines::Columns && self.reading == Reading::RightToLeft {
                    parts.reverse();
                }
                for part in parts {
                    self.read(part, depth + 1, found);
                }
                return;
            }
        }
        found.push(piece);
    }
}

/// The panels among `pieces`, each scrap too small to be one (words between panels, a bubble in
/// the gutter) joined to the panel nearest it; a page's number is left out.
fn without_scraps(pieces: Vec<Piece>, ink: &Ink) -> Vec<Piece> {
    let page = ink.width * ink.height;
    let small = |p: &Piece| {
        p.area() * 60 < page || p.width() * 12 < ink.width || p.height() * 20 < ink.height
    };
    let (scraps, mut panels): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(small);
    for scrap in scraps {
        let at_edge = scrap.bottom * 20 < ink.height || scrap.top * 20 > ink.height * 19;
        if at_edge && scrap.area() * 250 < page {
            continue;
        }
        if let Some(nearest) = panels.iter_mut().min_by_key(|p| p.gap(scrap)) {
            *nearest = nearest.with(scrap);
        }
    }
    panels
}

/// The panels of `page` in reading order, in its pixels; none when it's read whole. Two facing
/// pages in one image are read one after the other.
pub fn panels(page: &GrayImage, reading: Reading) -> Vec<Panel> {
    if page.width() < 50 || page.height() < 50 {
        return Vec::new();
    }
    // A page cropped to its panels' borders shows those instead of a margin, so its gutters may
    // still be white.
    let shades = match margin(page) {
        Some(light) if light >= WHITE => vec![light],
        dark => vec![255, dark.unwrap_or(0)],
    };
    let mut best = Vec::new();
    for shade in shades {
        let found = cut_up(&Ink::of(page, shade), reading);
        if found.len() > best.len() {
            best = found;
        }
    }
    best
}

/// The panels of the page `ink` is of.
fn cut_up(ink: &Ink, reading: Reading) -> Vec<Panel> {
    let whole = Piece {
        left: 0,
        top: 0,
        right: ink.width,
        bottom: ink.height,
    };
    let cutter = Cutter {
        ink,
        reading,
        gutter: (ink.width.min(ink.height) / 150).max(3),
    };
    let mut found = Vec::new();
    for half in facing(&cutter, whole) {
        cutter.read(half, 0, &mut found);
    }
    let found = without_scraps(found, ink);
    let covered: usize = found.iter().map(|p| ink.within(*p)).sum();
    if !(2..=MOST).contains(&found.len()) || covered * 100 < ink.within(whole) * 97 {
        return Vec::new();
    }
    found
        .into_iter()
        .map(|p| Panel {
            x: p.left as u32,
            y: p.top as u32,
            width: p.width() as u32,
            height: p.height() as u32,
        })
        .collect()
}

/// The two pages of an image wider than it's tall, in reading order, when an empty band runs
/// down its middle; else the image as it is.
fn facing(cutter: &Cutter, whole: Piece) -> Vec<Piece> {
    if whole.width() * 10 < whole.height() * 11 {
        return vec![whole];
    }
    let middle = whole.width() / 2;
    let near = whole.width() / 20;
    let seam = (middle - near..middle + near)
        .filter(|&at| Lines::Columns.empty(cutter.ink, whole, at))
        .min_by_key(|at| at.abs_diff(middle));
    let Some(seam) = seam else {
        return vec![whole];
    };
    let mut halves = vec![
        Lines::Columns.part(whole, 0, seam),
        Lines::Columns.part(whole, seam, whole.width()),
    ];
    if cutter.reading == Reading::RightToLeft {
        halves.reverse();
    }
    halves
}

#[cfg(test)]
mod tests;
