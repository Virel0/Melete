//! PDFs, read and drawn with `hayro` (pure Rust) in a process of their own: Melete runs itself
//! as `melete pdf-sizes <file>` or `melete pdf-page <file> <page> <width> <height>`, and that
//! process limits its own memory and processor time before it opens the file, and is killed if
//! it runs past [`LIMIT`]. A hostile or broken PDF can take down only that process, never the
//! server. Pages come back as their sizes in points, or drawn as a PPM image on a white page.

use std::io::Read as _;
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
/// How long the process may run, by the clock and on the processor, and the memory it may map.
pub const LIMIT: Duration = Duration::from_secs(30);
const CPU_SECONDS: u64 = 30;
const MOST_MEMORY: u64 = 4 << 30;
/// Most bytes read back from the process: a page drawn at its largest, and a header.
const MOST_OUTPUT: u64 = MOST_PIXELS as u64 * 3 + 64;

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

/// Each page's size in points (width, height, as it's shown), from the process at `renderer`.
///
/// # Errors
///
/// When the PDF can't be read, has more than [`MOST_PAGES`] pages, or the process fails.
pub fn sizes(renderer: &Path, pdf: &Path) -> anyhow::Result<Vec<(f32, f32)>> {
    let out = run(renderer, &["pdf-sizes".as_ref(), pdf.as_os_str()])?;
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

/// Page `index` drawn to fit within `most_width` by `most_height` (larger than its size in
/// points if need be), as a PPM image, from the process at `renderer`.
///
/// # Errors
///
/// When the page can't be drawn in time or within the memory allowed.
pub fn page(
    renderer: &Path,
    pdf: &Path,
    index: usize,
    (most_width, most_height): (u32, u32),
) -> anyhow::Result<Vec<u8>> {
    let numbers = [
        index.to_string(),
        most_width.to_string(),
        most_height.to_string(),
    ];
    let mut args = vec!["pdf-page".as_ref(), pdf.as_os_str()];
    args.extend(numbers.iter().map(std::ffi::OsStr::new));
    run(renderer, &args)
}

/// Runs the renderer with `args`, killing it past [`LIMIT`]; its output, at most
/// [`MOST_OUTPUT`] bytes.
fn run(renderer: &Path, args: &[&std::ffi::OsStr]) -> anyhow::Result<Vec<u8>> {
    let mut child = Command::new(renderer)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting the PDF reader")?;
    let mut stdout = child.stdout.take().context("no output")?;
    let mut stderr = child.stderr.take().context("no errors")?;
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
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("drawing took longer than {} seconds", LIMIT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let out = reading
        .join()
        .map_err(|_| anyhow::anyhow!("reading its output failed"))??;
    let why = why.join().unwrap_or_default();
    if !status.success() {
        bail!(
            "{}",
            why.trim()
                .lines()
                .last()
                .unwrap_or("the PDF couldn't be read")
        );
    }
    if out.len() as u64 > MOST_OUTPUT {
        bail!("it drew more than a page");
    }
    Ok(out)
}

/// When `args` ask for a PDF's sizes or a page, does it (in this process, which is then
/// limited) and gives the exit code; None for any other command.
pub fn child(args: &[String]) -> Option<i32> {
    let (command, rest) = args.split_first()?;
    if command != "pdf-sizes" && command != "pdf-page" {
        return None;
    }
    let done = limit_self().and_then(|()| match (command.as_str(), rest) {
        ("pdf-sizes", [path]) => answer_sizes(Path::new(path)),
        ("pdf-page", [path, index, width, height]) => answer_page(
            Path::new(path),
            index.parse()?,
            (width.parse()?, height.parse()?),
        ),
        _ => bail!("usage: melete pdf-sizes <file> | pdf-page <file> <page> <width> <height>"),
    });
    match done {
        Ok(()) => Some(0),
        Err(err) => {
            eprintln!("{err:#}");
            Some(1)
        }
    }
}

/// Limits this process's memory and processor time, before any PDF is opened.
fn limit_self() -> anyhow::Result<()> {
    for (resource, most) in [
        (libc::RLIMIT_AS, MOST_MEMORY),
        (libc::RLIMIT_CPU, CPU_SECONDS),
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

fn open(path: &Path) -> anyhow::Result<hayro::hayro_syntax::Pdf> {
    let size = std::fs::metadata(path)?.len();
    if size > MOST_BYTES {
        bail!("the PDF is larger than {MOST_BYTES} bytes");
    }
    let bytes = std::fs::read(path)?;
    let pdf = hayro::hayro_syntax::Pdf::new(bytes)
        .map_err(|err| anyhow::anyhow!("the PDF can't be read: {err}"))?;
    if pdf.pages().len() > MOST_PAGES {
        bail!("the PDF has more than {MOST_PAGES} pages");
    }
    Ok(pdf)
}

fn answer_sizes(path: &Path) -> anyhow::Result<()> {
    use std::io::Write as _;
    let pdf = open(path)?;
    let mut out = std::io::stdout().lock();
    for page in pdf.pages().iter() {
        let (width, height) = page.render_dimensions();
        writeln!(out, "{width} {height}")?;
    }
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

fn answer_page(path: &Path, index: usize, most: (u32, u32)) -> anyhow::Result<()> {
    use std::io::Write as _;
    let pdf = open(path)?;
    let page = pdf.pages().get(index).context("the PDF has no such page")?;
    let (width, height) = page.render_dimensions();
    let scale = scale(width, height, most) as f32;
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let (w, h) = (pixmap.width(), pixmap.height());
    if w == 0 || h == 0 {
        bail!("the page has no size");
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
