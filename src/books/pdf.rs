//! PDFs, read and drawn with `hayro` (pure Rust) in a process of their own: Melete runs itself
//! as `melete pdf-sizes` or `melete pdf-page <page> <width> <height>`, given the PDF on its
//! standard input, and that process limits its own memory and processor time before it reads
//! the PDF, and is killed if it runs past [`LIMIT`] once it has it. The server reads the file
//! (from a network share, often), so a slow read never counts against the drawing's time. A
//! hostile or broken PDF can take down only that process, never the server. Pages come back
//! as their sizes in points, or drawn as a PPM image on a white page. An encrypted PDF is never
//! read, whatever its password.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};

/// The largest PDF read.
pub const MOST_BYTES: u64 = 512 << 20;
/// Most pages a PDF may have.
pub const MOST_PAGES: usize = 5_000;
/// Most pixels a page is drawn with, and the longest side.
const MOST_PIXELS: f64 = 100_000_000.0;
const MOST_SIDE: f64 = 16_000.0;
/// How long the process may run once it has the PDF, by the clock and on the processor, and
/// the memory it may map.
pub const LIMIT: Duration = Duration::from_secs(30);
const CPU_SECONDS: u64 = 30;
const MOST_MEMORY: u64 = 4 << 30;
/// Most bytes read back from the process: a page drawn at its largest, and a header.
const MOST_OUTPUT: u64 = MOST_PIXELS as u64 * 3 + 64;
/// The process's exit code when the PDF, or the page at the size asked, can't be read or drawn.
const UNREADABLE_EXIT: i32 = 2;

/// This program, which draws PDFs when run as `pdf-sizes` or `pdf-page`; set once at start.
static RENDERER: OnceLock<PathBuf> = OnceLock::new();

/// Notes the program that draws PDFs: Melete itself.
pub fn set_renderer(path: PathBuf) {
    let _ = RENDERER.set(path);
}

/// The program that draws PDFs, once set; without one, PDFs aren't read.
pub fn renderer() -> Option<&'static PathBuf> {
    RENDERER.get()
}

/// A PDF, or a page of it at the size asked, that can't be read or drawn: asked the same way
/// again, the answer is the same. Anything else (the time running out, the process killed or
/// not starting) may go another way next time.
#[derive(Debug)]
pub struct Unreadable(pub String);

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

/// Whether `err` says the PDF or page can't be read or drawn, the same each time
/// ([`Unreadable`]), rather than that reading it failed this once.
pub fn unreadable(err: &anyhow::Error) -> bool {
    err.downcast_ref::<Unreadable>().is_some()
}

fn refuse(why: String) -> anyhow::Error {
    Unreadable(why).into()
}

/// The PDF at `path`, read whole for the process that reads it.
///
/// # Errors
///
/// [`Unreadable`] when it's larger than [`MOST_BYTES`]; any other error when it can't be read.
pub fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > MOST_BYTES {
        return Err(refuse(format!("the PDF is larger than {MOST_BYTES} bytes")));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size)?);
    file.take(MOST_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(refuse(format!("the PDF is larger than {MOST_BYTES} bytes")));
    }
    Ok(bytes)
}

/// Whether the PDF `pdf` is encrypted: whether it names an `/Encrypt` dictionary, however the
/// name is spelt (`/Encr#79pt` is the same name). Any security handler counts, an empty
/// password included; the name anywhere in the file counts, so a doubt is a yes.
pub fn encrypted(pdf: &[u8]) -> bool {
    const NAME: &[u8] = b"Encrypt";
    // White space and delimiters end a name.
    let ends = |b: u8| {
        matches!(
            b,
            0 | b'\t'
                | b'\n'
                | 0x0C
                | b'\r'
                | b' '
                | b'('
                | b')'
                | b'<'
                | b'>'
                | b'['
                | b']'
                | b'{'
                | b'}'
                | b'/'
                | b'%'
        )
    };
    let hex = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16));
    let mut at = 0;
    while let Some(slash) = pdf[at..].iter().position(|b| *b == b'/') {
        at += slash + 1;
        let (mut name, mut length) = ([0u8; 8], 0usize);
        while let Some(&byte) = pdf.get(at)
            && !ends(byte)
        {
            let byte = match (byte, hex(pdf.get(at + 1)), hex(pdf.get(at + 2))) {
                (b'#', Some(high), Some(low)) => {
                    at += 3;
                    (high * 16 + low) as u8
                }
                _ => {
                    at += 1;
                    byte
                }
            };
            if let Some(slot) = name.get_mut(length) {
                *slot = byte;
            }
            length += 1;
        }
        if name.get(..length) == Some(NAME) {
            return true;
        }
    }
    false
}

/// Each page's size in points (width, height, as it's shown) of the PDF `pdf`, from the
/// process at `renderer`.
///
/// # Errors
///
/// [`Unreadable`] when the PDF can't be read or has more than [`MOST_PAGES`] pages; any other
/// error when the process fails (runs out of time, say).
pub fn sizes(renderer: &Path, pdf: Vec<u8>) -> anyhow::Result<Vec<(f32, f32)>> {
    let out = run(renderer, &["pdf-sizes"], pdf, LIMIT)?;
    let text = String::from_utf8(out).context("its page sizes aren't text")?;
    text.lines()
        .map(|line| {
            let (w, h) = line
                .split_once(' ')
                .context("a page size isn't two numbers")?;
            Ok((w.parse()?, h.parse()?))
        })
        .collect()
}

/// Page `index` of the PDF `pdf` drawn to fit within `most_width` by `most_height` (larger
/// than its size in points if need be), as a PPM image, from the process at `renderer`.
///
/// # Errors
///
/// [`Unreadable`] when the PDF or the page at that size can't be read or drawn; any other
/// error when the process fails (runs out of time or memory, say).
pub fn page(
    renderer: &Path,
    pdf: Vec<u8>,
    index: usize,
    (most_width, most_height): (u32, u32),
) -> anyhow::Result<Vec<u8>> {
    let numbers = [
        index.to_string(),
        most_width.to_string(),
        most_height.to_string(),
    ];
    let mut args = vec!["pdf-page"];
    args.extend(numbers.iter().map(String::as_str));
    run(renderer, &args, pdf, LIMIT)
}

/// Runs the renderer with `args`, handing it `input` on its standard input, and killing it
/// past `limit` from when it has taken that in; its output, at most [`MOST_OUTPUT`] bytes.
fn run(renderer: &Path, args: &[&str], input: Vec<u8>, limit: Duration) -> anyhow::Result<Vec<u8>> {
    let mut child = Command::new(renderer)
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting the PDF reader")?;
    let mut stdin = child.stdin.take().context("no input")?;
    let mut stdout = child.stdout.take().context("no output")?;
    let mut stderr = child.stderr.take().context("no errors")?;
    // A process that stops early stops reading: its exit says why, not the write.
    let writing = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let reading = std::thread::spawn(move || {
        let mut out = Vec::new();
        (&mut stdout)
            .take(MOST_OUTPUT + 1)
            .read_to_end(&mut out)
            .map(|_| out)
    });
    let why = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = (&mut stderr).take(4096).read_to_string(&mut text);
        text
    });
    // Taking a PDF in from memory is quick; the clock that counts starts once it has.
    let spawned = Instant::now();
    let mut given: Option<Instant> = None;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if given.is_none() && writing.is_finished() {
            given = Some(Instant::now());
        }
        if given.unwrap_or(spawned).elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!("drawing took longer than {} seconds", limit.as_secs());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = writing.join();
    let out = reading
        .join()
        .map_err(|_| anyhow::anyhow!("reading its output failed"))??;
    let why = why.join().unwrap_or_default();
    let said = why.trim().lines().last().unwrap_or_default().to_owned();
    if status.code() == Some(UNREADABLE_EXIT) {
        return Err(refuse(if said.is_empty() {
            "the PDF couldn't be read".to_owned()
        } else {
            said
        }));
    }
    if !status.success() {
        bail!(
            "the PDF reader stopped ({status}){}",
            if said.is_empty() {
                String::new()
            } else {
                format!(": {said}")
            }
        );
    }
    if out.len() as u64 > MOST_OUTPUT {
        bail!("it drew more than a page");
    }
    Ok(out)
}

/// When `args` ask for a PDF's sizes or a page, does it (in this process, which is then
/// limited) and gives the exit code; None for any other command. Run before the log starts:
/// what this process writes to its standard output is the answer, and nothing else.
pub fn child(args: &[String]) -> Option<i32> {
    let (command, rest) = args.split_first()?;
    if command != "pdf-sizes" && command != "pdf-page" && command != "pdf-info" {
        return None;
    }
    let done = limit_self().and_then(|()| match (command.as_str(), rest) {
        ("pdf-sizes", []) => answer_sizes(),
        ("pdf-info", []) => answer_info(),
        ("pdf-page", [index, width, height]) => {
            answer_page(index.parse()?, (width.parse()?, height.parse()?))
        }
        _ => bail!(
            "usage: melete pdf-sizes | pdf-info | pdf-page <page> <width> <height>, the PDF on standard input"
        ),
    });
    match done {
        Ok(()) => Some(0),
        Err(err) => {
            eprintln!("{err:#}");
            Some(if unreadable(&err) { UNREADABLE_EXIT } else { 1 })
        }
    }
}

/// Limits this process's memory and processor time, and leaves no core file if it's killed,
/// before any PDF is read.
fn limit_self() -> anyhow::Result<()> {
    for (resource, most) in [
        (libc::RLIMIT_AS, MOST_MEMORY),
        (libc::RLIMIT_CPU, CPU_SECONDS),
        (libc::RLIMIT_CORE, 0),
    ] {
        let limit = libc::rlimit {
            rlim_cur: most,
            rlim_max: most,
        };
        // SAFETY: setrlimit reads the struct it's given and nothing else.
        if unsafe { libc::setrlimit(resource, &raw const limit) } != 0 {
            bail!(
                "couldn't limit the PDF reader: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    Ok(())
}

/// The PDF on standard input, opened; an encrypted one isn't.
fn open() -> anyhow::Result<hayro::hayro_syntax::Pdf> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(refuse(format!("the PDF is larger than {MOST_BYTES} bytes")));
    }
    if encrypted(&bytes) {
        return Err(refuse("the PDF is encrypted".to_owned()));
    }
    let pdf = hayro::hayro_syntax::Pdf::new(bytes)
        .map_err(|err| refuse(format!("the PDF can't be read: {err}")))?;
    if pdf.pages().len() > MOST_PAGES {
        return Err(refuse(format!("the PDF has more than {MOST_PAGES} pages")));
    }
    Ok(pdf)
}

fn answer_sizes() -> anyhow::Result<()> {
    let pdf = open()?;
    let mut out = std::io::stdout().lock();
    for page in pdf.pages().iter() {
        let (width, height) = page.render_dimensions();
        writeln!(out, "{width} {height}")?;
    }
    Ok(())
}

/// The title and author the PDF `pdf` gives in its document information, from the process at
/// `renderer`; None for either it doesn't give.
///
/// # Errors
///
/// [`Unreadable`] when the PDF can't be read; any other error when the process fails.
pub fn info(renderer: &Path, pdf: Vec<u8>) -> anyhow::Result<(Option<String>, Option<String>)> {
    let out = run(renderer, &["pdf-info"], pdf, LIMIT)?;
    let text = String::from_utf8(out).context("its information isn't text")?;
    let mut lines = text
        .lines()
        .map(|l| Some(l.trim().to_owned()).filter(|l| !l.is_empty()));
    Ok((lines.next().flatten(), lines.next().flatten()))
}

/// A PDF text string: UTF-16 after its byte order mark, else each byte a character.
fn pdf_text(bytes: &[u8]) -> String {
    let text = match bytes {
        [0xFE, 0xFF, rest @ ..] => String::from_utf16_lossy(
            &rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect::<Vec<_>>(),
        ),
        _ => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn answer_info() -> anyhow::Result<()> {
    let pdf = open()?;
    let metadata = pdf.metadata();
    let line = |field: &Option<Box<[u8]>>| field.as_deref().map(pdf_text).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", line(&metadata.title))?;
    writeln!(out, "{}", line(&metadata.author))?;
    Ok(())
}

/// The scale page of `width` by `height` points is drawn at to fit `most_width` by
/// `most_height`, within the most pixels and longest side allowed.
fn scale(width: f32, height: f32, (most_width, most_height): (u32, u32)) -> f64 {
    let (width, height) = (f64::from(width.max(1.0)), f64::from(height.max(1.0)));
    let fit = (f64::from(most_width).min(MOST_SIDE) / width)
        .min(f64::from(most_height).min(MOST_SIDE) / height);
    fit.min((MOST_PIXELS / (width * height)).sqrt())
}

fn answer_page(index: usize, most: (u32, u32)) -> anyhow::Result<()> {
    let pdf = open()?;
    let page = pdf
        .pages()
        .get(index)
        .ok_or_else(|| refuse("the PDF has no such page".to_owned()))?;
    let (width, height) = page.render_dimensions();
    let scale = scale(width, height, most) as f32;
    // A page hayro gives up on gives up the same way each time it's drawn at this size.
    let pixmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hayro::render(
            page,
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
            },
        )
    }))
    .map_err(|_| refuse("the page couldn't be drawn".to_owned()))?;
    let (w, h) = (pixmap.width(), pixmap.height());
    if w == 0 || h == 0 {
        return Err(refuse("the page has no size".to_owned()));
    }
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.reserve(usize::from(w) * usize::from(h) * 3);
    for pixel in pixmap.data() {
        // On a white page every pixel is opaque, so its colour needs no unpremultiplying.
        out.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
    }
    std::io::stdout().lock().write_all(&out)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
