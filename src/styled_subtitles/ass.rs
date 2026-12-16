//! A fetched ASS/SSA script, read as untrusted: UTF-8 text of a bounded size that really is a
//! script (its sections, its styles, every event line with times that read), styled rather than
//! plain, with enough dialogue to fit its timing by, and drawings small enough to show. And the
//! same script moved in time, every other byte kept as it was, except fonts and pictures packed
//! into the script itself (`[Fonts]`, `[Graphics]`): those are dropped, since only fonts checked
//! as fonts are kept.

/// The largest script kept, once unpacked.
pub const MAX_SCRIPT: usize = 4 * 1024 * 1024;

/// The most lines a script may have.
const MAX_LINES: usize = 200_000;

/// Fewer dialogue lines than this aren't enough to fit a script's timing by.
pub const MIN_DIALOGUE: usize = 20;

/// The latest time an event may have: no episode runs ten hours.
const LATEST: f64 = 10.0 * 3600.0;

/// The most drawing commands (`{\p1}…`) one event may carry, in bytes: more stalls a player.
const MAX_DRAWING: usize = 64 * 1024;

/// One event (a Dialogue or Comment line) of a script.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The line it's on, from 0.
    line: usize,
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// Spoken words shown plainly: a Dialogue line with text that isn't placed, moved, drawn or
    /// timed as karaoke. What's fitted against the video's speech or plain subtitles.
    pub spoken: bool,
    /// Bytes of drawing commands in it.
    drawing: usize,
}

/// A script that passed the checks.
#[derive(Debug, Clone)]
pub struct Script {
    text: String,
    /// The events, in the order they're written.
    pub events: Vec<Event>,
    /// The event Format line's columns: where Start, End and Text are, and how many there are.
    columns: Columns,
    /// The lines of sections packed with fonts or pictures, left out when it's written.
    embedded: Vec<std::ops::Range<usize>>,
}

#[derive(Debug, Clone, Copy)]
struct Columns {
    start: usize,
    end: usize,
    count: usize,
}

impl Script {
    /// The spoken lines, as (start, end) in seconds, in time order.
    pub fn spoken(&self) -> Vec<(f64, f64)> {
        let mut spoken: Vec<(f64, f64)> = self
            .events
            .iter()
            .filter(|e| e.spoken)
            .map(|e| (e.start, e.end))
            .collect();
        spoken.sort_by(|a, b| a.0.total_cmp(&b.0));
        spoken
    }

    /// The script with each event moved by `offset(start)` seconds (the same for its start and
    /// end, so it keeps its length). An event that would end before the video starts is left
    /// out; one that would start before it starts at 0. Everything else is kept byte for byte.
    pub fn shifted(&self, offset: impl Fn(f64) -> f64) -> String {
        let crlf = self.text.contains("\r\n");
        let mut events = self.events.iter().peekable();
        let mut out = String::with_capacity(self.text.len());
        for (n, line) in self.text.lines().enumerate() {
            if self.embedded.iter().any(|r| r.contains(&n)) {
                continue;
            }
            let event = events.next_if(|e| e.line == n);
            let line = match event {
                Some(event) => {
                    let by = offset(event.start);
                    let (start, end) = (event.start + by, event.end + by);
                    if end < 0.0 {
                        continue;
                    }
                    retimed(line, self.columns, start.max(0.0), end)
                }
                None => line.to_owned(),
            };
            out.push_str(&line);
            out.push_str(if crlf { "\r\n" } else { "\n" });
        }
        out
    }
}

/// `line` (an event) with its Start and End columns written as `start` and `end`.
fn retimed(line: &str, columns: Columns, start: f64, end: f64) -> String {
    let Some((kind, fields)) = line.split_once(':') else {
        return line.to_owned();
    };
    let mut fields: Vec<String> = fields
        .splitn(columns.count, ',')
        .map(str::to_owned)
        .collect();
    let lead = |s: &str| if s.starts_with(' ') { " " } else { "" }.to_owned();
    if let Some(field) = fields.get_mut(columns.start) {
        *field = lead(field) + &format_time(start);
    }
    if let Some(field) = fields.get_mut(columns.end) {
        *field = lead(field) + &format_time(end);
    }
    format!("{kind}:{}", fields.join(","))
}

/// Seconds as ASS writes them: H:MM:SS.cc.
pub fn format_time(seconds: f64) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a time already checked to be between 0 and ten hours"
    )]
    let centis = (seconds.clamp(0.0, LATEST) * 100.0).round() as u64;
    format!(
        "{}:{:02}:{:02}.{:02}",
        centis / 360_000,
        centis / 6000 % 60,
        centis / 100 % 60,
        centis % 100
    )
}

/// A time as ASS writes it (H:MM:SS.cc, any number of digits after the point), in seconds.
pub fn parse_time(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let (whole, fraction) = s.split_once('.').unwrap_or((s, "0"));
    if !(digits(h) && digits(m) && digits(whole) && digits(fraction)) || m.len() > 2 {
        return None;
    }
    let (h, m): (f64, f64) = (h.parse().ok()?, m.parse().ok()?);
    let s: f64 = format!("{whole}.{fraction}").parse().ok()?;
    let seconds = h * 3600.0 + m * 60.0 + s;
    (m < 60.0 && s < 60.0 && seconds <= LATEST).then_some(seconds)
}

/// Reads `bytes` as a fetched script; why not when they aren't one this can keep.
pub fn read(bytes: &[u8]) -> Result<Script, String> {
    if bytes.len() > MAX_SCRIPT {
        return Err("the subtitles are larger than allowed".to_owned());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the subtitles aren't UTF-8 text".to_owned())?
        .trim_start_matches('\u{feff}');
    if text.contains('\0') {
        return Err("the subtitles aren't text".to_owned());
    }
    let script = parse(text)?;
    let spoken = script.events.iter().filter(|e| e.spoken).count();
    if spoken < MIN_DIALOGUE {
        return Err(format!(
            "the subtitles have {spoken} lines of dialogue, too few to check their timing by"
        ));
    }
    if !crate::subtitles::styled_ass(text) {
        return Err("the subtitles aren't styled".to_owned());
    }
    let drawn: usize = script.events.iter().map(|e| e.drawing).sum();
    if drawn > text.len() / 2 || script.events.iter().any(|e| e.drawing > MAX_DRAWING) {
        return Err("the subtitles' drawings are too large to show".to_owned());
    }
    Ok(script)
}

/// Where a script is while it's read.
#[derive(PartialEq)]
enum Section {
    None,
    Info,
    Styles,
    Events,
    /// Fonts or pictures packed into the script.
    Embedded,
    Other,
}

/// The script's sections and events, checked.
fn parse(text: &str) -> Result<Script, String> {
    let wrong = |n: usize, why: &str| Err(format!("not an ASS script: line {}: {why}", n + 1));
    let mut section = Section::None;
    let (mut info, mut styles, mut columns) = (false, 0, None::<(Columns, Option<usize>)>);
    let mut events = Vec::new();
    let mut embedded: Vec<std::ops::Range<usize>> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if n >= MAX_LINES {
            return Err("the subtitles have too many lines".to_owned());
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with("!:") {
            continue;
        }
        if line.starts_with('[') {
            let next = match line.to_ascii_lowercase().as_str() {
                "[script info]" => Section::Info,
                "[v4+ styles]" | "[v4 styles]" | "[v4 styles+]" => Section::Styles,
                "[events]" => Section::Events,
                "[fonts]" | "[graphics]" => Section::Embedded,
                // Packed data can start with a bracket too.
                _ if section == Section::Embedded => continue,
                _ if line.ends_with(']') => Section::Other,
                _ => return wrong(n, "a section name that doesn't close"),
            };
            if section == Section::Embedded
                && let Some(last) = embedded.last_mut()
            {
                last.end = n;
            }
            if next == Section::Embedded {
                embedded.push(n..usize::MAX);
            }
            section = next;
            info |= section == Section::Info;
            continue;
        }
        if section == Section::Embedded {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            if section == Section::Other {
                continue;
            }
            return wrong(n, "a line that isn't `name: value`");
        };
        let key = key.trim().to_ascii_lowercase();
        match section {
            Section::None => return wrong(n, "text before the first section"),
            Section::Styles if key == "style" => styles += 1,
            Section::Events if key == "format" => columns = Some(event_columns(rest)?),
            Section::Events if key == "dialogue" || key == "comment" => {
                let Some((columns, style)) = columns else {
                    return wrong(n, "an event before the events' Format line");
                };
                match event(n, rest, columns, style, key == "dialogue") {
                    Some(event) => events.push(event),
                    None => return wrong(n, "an event whose times don't read"),
                }
            }
            _ => {}
        }
    }
    if !info {
        return Err("not an ASS script: it has no [Script Info]".to_owned());
    }
    if styles == 0 {
        return Err("not an ASS script: it has no styles".to_owned());
    }
    let Some((columns, _)) = columns else {
        return Err("not an ASS script: it has no [Events] Format line".to_owned());
    };
    Ok(Script {
        text: text.to_owned(),
        events,
        columns,
        embedded,
    })
}

/// Where Start, End, Style and Text are in an events Format line.
fn event_columns(format: &str) -> Result<(Columns, Option<usize>), String> {
    let names: Vec<String> = format
        .split(',')
        .map(|n| n.trim().to_ascii_lowercase())
        .collect();
    let at = |name: &str| names.iter().position(|n| n == name);
    match (at("start"), at("end"), at("text")) {
        (Some(start), Some(end), Some(text)) if text == names.len() - 1 => Ok((
            Columns {
                start,
                end,
                count: names.len(),
            },
            at("style"),
        )),
        _ => Err(
            "not an ASS script: the events' Format line lacks Start, End or Text last".to_owned(),
        ),
    }
}

/// One event line, after its `Dialogue:` or `Comment:`.
fn event(
    line: usize,
    fields: &str,
    columns: Columns,
    style: Option<usize>,
    dialogue: bool,
) -> Option<Event> {
    let fields: Vec<&str> = fields.splitn(columns.count, ',').collect();
    if fields.len() < columns.count {
        return None;
    }
    let start = parse_time(fields.get(columns.start)?)?;
    let end = parse_time(fields.get(columns.end)?)?;
    if end < start {
        return None;
    }
    let text = fields.last().copied().unwrap_or_default();
    let style = style
        .and_then(|s| fields.get(s))
        .copied()
        .unwrap_or_default();
    Some(Event {
        line,
        start,
        end,
        spoken: dialogue && spoken(style, text),
        drawing: drawing(text),
    })
}

/// How many bytes of `text` (an event's) are drawing commands: what follows a `\p` with a scale
/// above 0, outside override blocks, until a `\p0`.
fn drawing(text: &str) -> usize {
    let bytes = text.as_bytes();
    let (mut inside, mut drawing, mut count) = (false, false, 0);
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => inside = true,
            b'}' => inside = false,
            b'\\' if inside && bytes.get(i + 1) == Some(&b'p') => {
                let scale = bytes.get(i + 2..).unwrap_or_default();
                let digits = scale.iter().take_while(|d| d.is_ascii_digit()).count();
                if digits > 0 {
                    drawing = scale[..digits].iter().any(|d| *d != b'0');
                }
            }
            _ if !inside && drawing => count += 1,
            _ => {}
        }
    }
    count
}

/// Whether a dialogue line's text is words shown plainly: some text outside its override
/// blocks, none of which typesets, in a style not named for signs or songs.
fn spoken(style: &str, text: &str) -> bool {
    let style = style.trim().to_ascii_lowercase();
    if [
        "sign", "song", "karaoke", "romaji", "kanji", "title", "op", "ed",
    ]
    .iter()
    .any(|word| {
        style
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == *word)
    }) {
        return false;
    }
    let mut words = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => inside = true,
            '}' => inside = false,
            _ if !inside => words.push(c),
            _ => {}
        }
    }
    let words = words
        .replace("\\N", " ")
        .replace("\\n", " ")
        .replace("\\h", " ");
    !words.trim().is_empty() && !crate::subtitles::typesets(text)
}

/// The kind of font `bytes` are, by their first bytes: one of the types fonts are offered as.
/// None for anything that isn't a font.
pub fn font_type(bytes: &[u8]) -> Option<&'static str> {
    let magic = bytes.get(..4)?;
    Some(match magic {
        [0, 1, 0, 0] | b"true" => "font/ttf",
        b"OTTO" => "font/otf",
        b"ttcf" => "font/collection",
        b"wOFF" => "font/woff",
        b"wOF2" => "font/woff2",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests;
