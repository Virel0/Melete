//! A machine-made subtitle as styled ASS, made from the WebVTT kept for it when a player asks,
//! so players that draw ASS show it the way good anime subtitles look: white letters in one
//! clear typeface ([`font`]) with a dark outline and a soft shadow, sized to the picture,
//! bottom centre inside safe margins, two lines at most, and italics where the text has them.
//! Nothing is kept: the WebVTT stays what's stored, and players that don't draw ASS keep it.

use std::fmt::Write as _;

pub mod font;

#[cfg(test)]
mod tests;

/// The picture a script is laid out for when the video's size isn't known.
const USUAL_PICTURE: (i64, i64) = (1920, 1080);
/// Letters on a line before it's split in two: the usual limit for subtitles.
const LONGEST_LINE: usize = 42;
/// The smallest a line too wide for the picture is shrunk to, in percent.
const SMALLEST_SCALE: f64 = 50.0;

/// How the lines look on a picture of a given size, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The picture's width and height: the script's `PlayResX` and `PlayResY`.
    pub picture: (i64, i64),
    /// The font size.
    pub size: i64,
    /// The outline's width.
    pub outline: f64,
    /// How far the shadow falls.
    pub shadow: f64,
    /// The space kept free left and right.
    pub sides: i64,
    /// The space kept free under the bottom line.
    pub bottom: i64,
}

impl Look {
    /// The look for a video `video` (width, height) pixels in size, or for a usual HD picture
    /// when that isn't known or makes no sense.
    #[must_use]
    pub fn for_video(video: Option<(i64, i64)>) -> Self {
        let sane = |side: i64| (16..=16_384).contains(&side);
        let (width, height) = video
            .filter(|&(w, h)| sane(w) && sane(h))
            .unwrap_or(USUAL_PICTURE);
        let tall = height as f64;
        Self {
            picture: (width, height),
            size: (tall * 0.068).round() as i64,
            outline: tall * 0.0033,
            shadow: tall * 0.0015,
            sides: (width as f64 * 0.1).round() as i64,
            bottom: (tall * 0.05).round() as i64,
        }
    }

    /// How wide a line may be: the picture less its sides, with a little to spare.
    fn room(&self) -> f64 {
        (self.picture.0 - 2 * self.sides) as f64 * 0.98
    }
}

/// The WebVTT `vtt` as a styled ASS script titled `title`, laid out for a video `video` pixels
/// in size; None when the font has no letter for something in it (Japanese, say), so the
/// WebVTT is shown instead with the player's own fonts.
#[must_use]
pub fn styled(vtt: &str, title: &str, video: Option<(i64, i64)>) -> Option<String> {
    if !drawable(vtt) {
        return None;
    }
    let look = Look::for_video(video);
    let mut script = header(title, &look);
    for cue in cues(vtt) {
        let Some((lines, scale)) = laid_out(cue.lines, &look) else {
            continue;
        };
        let _ = writeln!(
            script,
            "Dialogue: 0,{},{},Default,,0,0,0,,{}",
            clock(cue.start),
            clock(cue.end),
            text(&lines, scale)
        );
    }
    Some(script)
}

/// Whether the font has a letter for everything the WebVTT `vtt` says, so [`styled`] makes a
/// script of it.
#[must_use]
pub fn drawable(vtt: &str) -> bool {
    cues(vtt)
        .iter()
        .flat_map(|cue| cue.lines.iter().flatten())
        .all(|l| l.c == ' ' || font::has(l.c))
}

/// The script's information and its one style.
fn header(title: &str, look: &Look) -> String {
    let (width, height) = look.picture;
    format!(
        "[Script Info]\n\
         ; Made on this server from a machine-made subtitle: its lines can be wrong.\n\
         Title: {title}\n\
         ScriptType: v4.00+\n\
         WrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\
         YCbCr Matrix: None\n\
         PlayResX: {width}\n\
         PlayResY: {height}\n\
         \n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,{family},{size},&H00FFFFFF,&H000000FF,&H00101010,&H80000000,0,0,0,0,\
         100,100,0,0,1,{outline:.1},{shadow:.1},2,{sides},{sides},{bottom},1\n\
         \n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        family = font::FAMILY,
        size = look.size,
        outline = look.outline,
        shadow = look.shadow,
        sides = look.sides,
        bottom = look.bottom,
    )
}

/// One character of a line, and whether it's in italics or bold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Letter {
    c: char,
    italic: bool,
    bold: bool,
}

type Line = Vec<Letter>;

/// One cue of a WebVTT file: when it shows and hides, in milliseconds, and its lines.
#[derive(Debug)]
struct Cue {
    start: u64,
    end: u64,
    lines: Vec<Line>,
}

/// The cues of a WebVTT file, in order: its header, notes, styles and regions left out.
fn cues(vtt: &str) -> Vec<Cue> {
    let vtt = vtt.replace("\r\n", "\n").replace('\r', "\n");
    vtt.split("\n\n")
        .filter_map(|block| {
            let rows: Vec<&str> = block.lines().skip_while(|r| r.trim().is_empty()).collect();
            // The timing is the first row, or the second after the cue's name.
            let at = rows.iter().take(2).position(|r| r.contains("-->"))?;
            let (start, end) = timing(rows[at])?;
            let mut style = Style::default();
            let lines = rows[at + 1..]
                .iter()
                .map(|row| letters(row, &mut style))
                .collect();
            Some(Cue { start, end, lines })
        })
        .collect()
}

/// A timing row's start and end, in milliseconds; its settings are left out.
fn timing(row: &str) -> Option<(u64, u64)> {
    let (start, rest) = row.split_once("-->")?;
    Some((time(start.trim())?, time(rest.split_whitespace().next()?)?))
}

/// A WebVTT time (`01:02:03.456` or `02:03.456`) in milliseconds.
fn time(text: &str) -> Option<u64> {
    let (clock, millis) = text.split_once('.')?;
    let number = |part: &str| {
        // Six digits at most, so no sum below overflows.
        ((1..=6).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u64>().ok())
            .flatten()
    };
    let parts = clock.split(':').map(number).collect::<Option<Vec<u64>>>()?;
    let (hours, minutes, seconds) = match parts[..] {
        [h, m, s] => (h, m, s),
        [m, s] => (0, m, s),
        _ => return None,
    };
    if millis.len() != 3 || minutes > 59 || seconds > 59 {
        return None;
    }
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + number(millis)?)
}

/// What the tags before a character have set: they carry on to the cue's next rows.
#[derive(Debug, Default)]
struct Style {
    italic: bool,
    bold: bool,
    /// Inside a ruby's reading (`<rt>`), which a line of subtitles leaves out.
    reading: bool,
}

/// A row of a cue's text as letters, its tags read and left out and its entities read.
fn letters(row: &str, style: &mut Style) -> Line {
    let mut line = Line::new();
    let mut rest = row;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix('<') {
            let end = after.find('>').map_or(after.len(), |e| e + 1);
            tag(&after[..end], style);
            rest = &after[end..];
            continue;
        }
        let (read, length) = entity(rest).unwrap_or((Some(c), c.len_utf8()));
        rest = &rest[length..];
        let Some(c) = read.filter(|_| !style.reading) else {
            continue;
        };
        let c = if c == '\t' { ' ' } else { c };
        if !c.is_control() && !invisible(c) {
            line.push(Letter {
                c,
                italic: style.italic,
                bold: style.bold,
            });
        }
    }
    line
}

/// Reads a tag (what's between `<` and `>`, the `>` included when there is one).
fn tag(tag: &str, style: &mut Style) {
    let tag = tag.trim_end_matches('>');
    let (closing, name) = match tag.strip_prefix('/') {
        Some(name) => (true, name),
        None => (false, tag),
    };
    match name.split(['.', ' ', '\t']).next().unwrap_or_default() {
        "i" => style.italic = !closing,
        "b" => style.bold = !closing,
        "rt" => style.reading = !closing,
        // Classes, voices, underlines, timestamps: nothing a subtitle line here shows.
        _ => {}
    }
}

/// The entity `rest` starts with, if it does: the character it stands for (None for marks
/// that show nothing) and how many bytes it takes.
fn entity(rest: &str) -> Option<(Option<char>, usize)> {
    let name = rest.strip_prefix('&')?;
    let end = name
        .char_indices()
        .take(10)
        .find(|&(_, c)| c == ';')
        .map(|(at, _)| at)?;
    let read = match &name[..end] {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "nbsp" => Some('\u{a0}'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "lrm" | "rlm" => None,
        number => {
            let number = number.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            Some(char::from_u32(code)?)
        }
    };
    Some((read, end + 2))
}

/// Marks that show nothing and only steer how text runs or joins.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// A cue's lines as they're shown, and the scale they're drawn at in percent; None when it
/// says nothing. Lines that fit are kept as they are; otherwise the words are put on one line,
/// or two of even width, and lines still wider than the picture are drawn smaller.
fn laid_out(lines: Vec<Line>, look: &Look) -> Option<(Vec<Line>, u32)> {
    let lines: Vec<Line> = lines
        .into_iter()
        .map(tidied)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let fits = |line: &Line| line.len() <= LONGEST_LINE && width(line, look) <= look.room();
    let lines = if lines.len() <= 2 && lines.iter().all(fits) {
        lines
    } else {
        let words: Vec<Line> = lines
            .iter()
            .flat_map(|l| l.split(|letter| letter.c == ' '))
            .map(<[Letter]>::to_vec)
            .collect();
        let whole = joined(&words);
        if words.len() < 2 || fits(&whole) {
            vec![whole]
        } else {
            split_evenly(&words, look)
        }
    };
    let widest = lines.iter().map(|l| width(l, look)).fold(0.0, f64::max);
    let scale = if widest > look.room() {
        (look.room() / widest * 100.0).floor().max(SMALLEST_SCALE) as u32
    } else {
        100
    };
    Some((lines, scale))
}

/// `words` on two lines whose widths are as even as can be, the top one the shorter on a tie.
fn split_evenly(words: &[Line], look: &Look) -> Vec<Line> {
    let mut best: Option<(f64, Line, Line)> = None;
    for at in 1..words.len() {
        let (top, bottom) = (joined(&words[..at]), joined(&words[at..]));
        let gap = width(&top, look) - width(&bottom, look);
        // A top line that's wider by as much as a shorter one is narrower loses the tie.
        let off = if gap > 0.0 { gap + 1e-6 } else { -gap };
        if best.as_ref().is_none_or(|(least, _, _)| off < *least) {
            best = Some((off, top, bottom));
        }
    }
    best.map_or_else(|| vec![joined(words)], |(_, top, bottom)| vec![top, bottom])
}

/// `words` with a space between each, in italics or bold only when the words on both sides
/// are.
fn joined(words: &[Line]) -> Line {
    let mut line = Line::new();
    for word in words {
        if let (Some(before), Some(after)) = (line.last(), word.first()) {
            line.push(Letter {
                c: ' ',
                italic: before.italic && after.italic,
                bold: before.bold && after.bold,
            });
        }
        line.extend_from_slice(word);
    }
    line
}

/// `line` with no space at either end and one space wherever there were several.
fn tidied(line: Line) -> Line {
    let words: Vec<Line> = line
        .split(|l| l.c == ' ')
        .filter(|w| !w.is_empty())
        .map(<[Letter]>::to_vec)
        .collect();
    joined(&words)
}

/// How wide `line` is drawn, in the picture's pixels.
fn width(line: &Line, look: &Look) -> f64 {
    font::width(line.iter().map(|l| l.c), look.size as f64).unwrap_or(f64::INFINITY)
}

/// `lines` as a dialogue line's text: the scale first when it isn't 100, italics and bold
/// turned on and off where they change, and the characters ASS reads as commands (`{`, `}`,
/// `\`) shown as written.
fn text(lines: &[Line], scale: u32) -> String {
    let mut out = String::new();
    if scale != 100 {
        let _ = write!(out, "{{\\fscx{scale}\\fscy{scale}}}");
    }
    let (mut italic, mut bold) = (false, false);
    for (n, line) in lines.iter().enumerate() {
        if n > 0 {
            out.push_str("\\N");
        }
        for letter in line {
            if (letter.italic, letter.bold) != (italic, bold) {
                out.push('{');
                if letter.italic != italic {
                    out.push_str(if letter.italic { "\\i1" } else { "\\i0" });
                }
                if letter.bold != bold {
                    out.push_str(if letter.bold { "\\b1" } else { "\\b0" });
                }
                out.push('}');
                (italic, bold) = (letter.italic, letter.bold);
            }
            match letter.c {
                '{' => out.push_str("\\{"),
                '}' => out.push_str("\\}"),
                // A zero-width space after it, so what follows (`N`, `n`, `h`, a brace) is
                // never read with it as a command.
                '\\' => out.push_str("\\\u{200b}"),
                '\u{a0}' => out.push_str("\\h"),
                c => out.push(c),
            }
        }
    }
    out
}

/// `millis` as ASS writes a time, to the hundredth of a second it holds, rounded to the
/// nearest: `1:02:03.46`.
fn clock(millis: u64) -> String {
    let hundredths = (millis + 5) / 10;
    format!(
        "{}:{:02}:{:02}.{:02}",
        hundredths / 360_000,
        hundredths / 6000 % 60,
        hundredths / 100 % 60,
        hundredths % 100
    )
}
