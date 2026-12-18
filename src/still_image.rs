//! Still images (artwork, album covers, artists' portraits) read, cropped, scaled and made JPEGs
//! in Melete itself, without ffmpeg.
//!
//! Every image is treated as hostile: they come from TMDB, the Cover Art Archive and the
//! library's own folders. Only JPEG, PNG, WebP and GIF are read (the build has no other
//! format), and an image's size is checked from its header before anything is decoded: no side
//! over [`MAX_SIDE`] pixels, and no more than [`MAX_BYTES`] for its pixels or the decoder's own
//! buffers. The work runs on a blocking thread, at most [`AT_ONCE`] images at a time, so the
//! async runtime is never held and a burst of large images can't take all the memory.
//!
//! Scaling down to a few pixels (for a backdrop's focus or a cover's colours) averages areas,
//! as ffmpeg's `area` scaler does; scaling for display is Lanczos (three lobes), as ffmpeg's
//! `lanczos` is, after averaging areas down to twice the size asked when the image is larger
//! still, which keeps the filter's memory and time small at no visible cost.

use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbImage};
use tokio::sync::Semaphore;

/// The longest side an image may have to be read.
pub const MAX_SIDE: u32 = 16_384;
/// The most memory an image's pixels (and the decoder's own buffers) may take to be read.
pub const MAX_BYTES: u64 = 256 << 20;
/// How many images are read at once; others wait their turn.
const AT_ONCE: usize = 2;
/// JPEG quality (1 to 100), with the colour at full resolution (4:4:4, all this encoder makes):
/// on photos within about a dB of ffmpeg's `-q:v 3` (4:2:0), as artwork was made before, at 1.2
/// to 1.6 times its bytes.
const QUALITY: u8 = 86;

static TURNS: Semaphore = Semaphore::const_new(AT_ONCE);

/// Runs `work` on the decoded image's pixels on a blocking thread, when it's this image's turn.
pub async fn with_pixels<T: Send + 'static>(
    image: &[u8],
    work: impl FnOnce(RgbImage) -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    let _turn = TURNS.acquire().await?;
    let bytes = image.to_vec();
    tokio::task::spawn_blocking(move || work(decode(&bytes)?.into_rgb8())).await?
}

/// The image in `bytes`, turned upright as its EXIF orientation says; an error when it isn't a
/// JPEG, PNG, WebP or GIF, is larger than the limits allow, or can't be read.
pub fn decode(bytes: &[u8]) -> anyhow::Result<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_BYTES);
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|err| anyhow::anyhow!("couldn't read the image: {err}"))?;
    // The decoders check the sides themselves; the pixels' size is checked here too, as not
    // every decoder counts it.
    let (width, height) = decoder.dimensions();
    anyhow::ensure!(
        width.max(height) <= MAX_SIDE && decoder.total_bytes() <= MAX_BYTES,
        "the image is too large to read ({width} by {height})"
    );
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|err| anyhow::anyhow!("couldn't read the image: {err}"))?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

/// The image at exactly `width` by `height`, each pixel the average of the area it covers, in
/// grey (BT.601's weights, as a JPEG's own luma is).
pub async fn grey(image: &[u8], width: usize, height: usize) -> anyhow::Result<Vec<u8>> {
    with_pixels(image, move |pixels| Ok(grey_of(&pixels, width, height))).await
}

/// [`grey`], of pixels already decoded.
pub fn grey_of(pixels: &RgbImage, width: usize, height: usize) -> Vec<u8> {
    area(pixels, width, height)
        .into_iter()
        .map(|[r, g, b]| to_byte(0.299 * r + 0.587 * g + 0.114 * b))
        .collect()
}

/// The image at exactly `side` by `side`, each pixel the average of the area it covers.
pub async fn rgb(image: &[u8], side: usize) -> anyhow::Result<Vec<[u8; 3]>> {
    with_pixels(image, move |pixels| {
        Ok(area(&pixels, side, side)
            .into_iter()
            .map(|pixel| pixel.map(to_byte))
            .collect())
    })
    .await
}

/// The image as a JPEG at most `width` pixels wide (never wider than it is), its shape kept and
/// its height even.
pub async fn jpeg(image: &[u8], width: u32) -> anyhow::Result<Vec<u8>> {
    with_pixels(image, move |pixels| as_jpeg(&pixels, width)).await
}

/// [`jpeg`], of pixels already decoded.
pub fn as_jpeg(pixels: &RgbImage, width: u32) -> anyhow::Result<Vec<u8>> {
    encode(&scaled(pixels, width))
}

/// The size an image `width` by `height` is shown at, at most `most` wide: never wider than it
/// is, its height even and its shape kept, rounded as ffmpeg's `scale=min(most,iw):-2` does.
pub fn display_size(width: u32, height: u32, most: u32) -> (u32, u32) {
    let to_width = width.min(most).max(1);
    let half = (f64::from(to_width) * f64::from(height) / f64::from(width) / 2.0).round();
    (to_width, (half as u32 * 2).max(2))
}

/// `image` at its display size for `width` (see [`display_size`]), by Lanczos.
fn scaled(image: &RgbImage, width: u32) -> RgbImage {
    let (to_width, to_height) = display_size(image.width(), image.height(), width);
    if (to_width, to_height) == image.dimensions() {
        return image.clone();
    }
    let (twice_width, twice_height) = (to_width * 2, to_height * 2);
    if image.width() > twice_width && image.height() > twice_height {
        let smaller = area(image, twice_width as usize, twice_height as usize);
        let smaller = RgbImage::from_fn(twice_width, twice_height, |x, y| {
            image::Rgb(smaller[(y * twice_width + x) as usize].map(to_byte))
        });
        return image::imageops::resize(&smaller, to_width, to_height, FilterType::Lanczos3);
    }
    image::imageops::resize(image, to_width, to_height, FilterType::Lanczos3)
}

/// `image` as a baseline JPEG at [`QUALITY`].
fn encode(image: &RgbImage) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(image)?;
    Ok(out)
}

fn to_byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// Which of `from` cells each of `to` cells covers along one side, and by how much of it.
fn spans(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (start, end) = (i as f64 * step, (i + 1) as f64 * step);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(from);
            (first..last)
                .map(|j| {
                    let covered = end.min(j as f64 + 1.0) - start.max(j as f64);
                    (j, (covered / step) as f32)
                })
                .filter(|(_, share)| *share > 0.0)
                .collect()
        })
        .collect()
}

/// `image` at `width` by `height`, each pixel the average of the area it covers (first along
/// each row, then down each column).
fn area(image: &RgbImage, width: usize, height: usize) -> Vec<[f32; 3]> {
    let (from_width, from_height) = (image.width() as usize, image.height() as usize);
    if from_width == 0 || from_height == 0 || width == 0 || height == 0 {
        return vec![[0.0; 3]; width * height];
    }
    let across = spans(from_width, width);
    let down = spans(from_height, height);
    let pixels = image.as_raw();
    let mut rows = vec![[0f32; 3]; width * from_height];
    for y in 0..from_height {
        let row = &pixels[y * from_width * 3..(y + 1) * from_width * 3];
        for (x, span) in across.iter().enumerate() {
            let mut sum = [0f32; 3];
            for &(j, share) in span {
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += f32::from(row[j * 3 + c]) * share;
                }
            }
            rows[y * width + x] = sum;
        }
    }
    let mut out = vec![[0f32; 3]; width * height];
    for (y, span) in down.iter().enumerate() {
        for x in 0..width {
            let mut sum = [0f32; 3];
            for &(j, share) in span {
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += rows[j * width + x][c] * share;
                }
            }
            out[y * width + x] = sum;
        }
    }
    out
}

#[cfg(test)]
mod tests;
