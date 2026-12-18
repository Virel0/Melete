use std::path::Path;

use super::*;

/// A small JPEG made here, `width` by `height`, of a gradient.
fn small_jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, 128]));
    encode(&image).unwrap()
}

/// `jpeg` with the size its frame header says changed to `width` by `height`; the rest is left,
/// so a decoder that believed it would have to allocate for that size.
fn claiming(mut jpeg: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
    let at = jpeg
        .windows(2)
        .position(|w| w == [0xff, 0xc0])
        .expect("a baseline frame header");
    jpeg[at + 5..at + 7].copy_from_slice(&height.to_be_bytes());
    jpeg[at + 7..at + 9].copy_from_slice(&width.to_be_bytes());
    jpeg
}

fn png(image: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// What ffmpeg makes of `path` with `filter`, as raw pixels of `format` (`gray`, `rgb24`), or as
/// a JPEG at `-q:v 3` (`mjpeg`), as Melete made artwork before.
fn ffmpeg(path: &Path, filter: &str, format: &str) -> Vec<u8> {
    let mut command = std::process::Command::new("ffmpeg");
    command
        .args(["-loglevel", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", filter]);
    if format == "mjpeg" {
        command.args([
            "-pix_fmt",
            "yuvj420p",
            "-q:v",
            "3",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
        ]);
    } else {
        command.args(["-f", "rawvideo", "-pix_fmt", format]);
    }
    let out = command.arg("pipe:1").output().expect("ffmpeg runs");
    assert!(out.status.success());
    out.stdout
}

/// A picture with detail everywhere, made by ffmpeg as a PNG, `size` (`1280x720`).
fn mandelbrot(path: &Path, size: &str) {
    let status = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("mandelbrot=s={size}"))
        .args(["-frames:v", "1"])
        .arg(path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
}

fn mean_difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let total: f64 = a
        .iter()
        .zip(b)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum();
    total / a.len() as f64
}

/// Peak signal-to-noise ratio of `image` against `reference`, in dB.
fn psnr(image: &[u8], reference: &[u8]) -> f64 {
    let error: f64 = image
        .iter()
        .zip(reference)
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum::<f64>()
        / image.len() as f64;
    10.0 * (255.0f64.powi(2) / error).log10()
}

#[test]
fn every_cell_is_shared_out_whole() {
    for (from, to) in [(1280, 64), (720, 36), (120, 48), (7, 3), (3, 7), (5, 5)] {
        let spans = spans(from, to);
        assert_eq!(spans.len(), to);
        for span in &spans {
            let total: f32 = span.iter().map(|(_, share)| share).sum();
            assert!((total - 1.0).abs() < 1e-4, "{from} to {to}: {span:?}");
        }
        let mut given = vec![0f32; from];
        for &(j, share) in spans.iter().flatten() {
            given[j] += share;
        }
        let each = to as f32 / from as f32;
        assert!(
            given.iter().all(|g| (g - each).abs() < 1e-4),
            "{from} to {to}"
        );
    }
}

#[test]
fn sizes_round_as_ffmpeg_does() {
    assert_eq!(display_size(800, 1200, 342), (342, 514));
    assert_eq!(display_size(1920, 1080, 780), (780, 438));
    assert_eq!(display_size(1920, 1080, 342), (342, 192));
    // Never wider than it is; the height made even.
    assert_eq!(display_size(300, 451, 342), (300, 452));
    assert_eq!(display_size(1, 1, 342), (1, 2));
}

/// A backdrop's focus and its grey pixels come out as they did through ffmpeg: within a level
/// on average, and the focus within a hundredth of the picture.
#[tokio::test]
async fn grey_pixels_are_ffmpegs_within_a_level() {
    let dir = tempfile::tempdir().unwrap();
    let backdrop = dir.path().join("b.jpg");
    crate::backdrop_focus::tests::backdrop(&backdrop, 50, 450);
    let detailed = dir.path().join("m.png");
    mandelbrot(&detailed, "1280x720");
    for path in [backdrop, detailed] {
        let ours = grey(&std::fs::read(&path).unwrap(), 64, 36).await.unwrap();
        let theirs = ffmpeg(&path, "scale=64:36:flags=area", "gray");
        let difference = mean_difference(&ours, &theirs);
        assert!(difference <= 1.0, "{path:?}: {difference}");
        let (ours, theirs) = (
            crate::backdrop_focus::focus(&ours, 64, 36),
            crate::backdrop_focus::focus(&theirs, 64, 36),
        );
        assert!(
            (ours.0 - theirs.0).abs() <= 0.01 && (ours.1 - theirs.1).abs() <= 0.01,
            "{path:?}: {ours:?} against {theirs:?}"
        );
    }
}

/// A cover's colour pixels come out as they did through ffmpeg: within a level on average.
#[tokio::test]
async fn colour_pixels_are_ffmpegs_within_a_level() {
    let dir = tempfile::tempdir().unwrap();
    let boxed = dir.path().join("box.png");
    let status = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg("color=c=0x102040:s=120x120,format=rgb24")
        .args(["-vf", "drawbox=x=30:y=30:w=60:h=60:color=0xf0c040:t=fill"])
        .args(["-frames:v", "1"])
        .arg(&boxed)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    let detailed = dir.path().join("m.png");
    mandelbrot(&detailed, "1000x1000");
    let photo_like = dir.path().join("m.jpg");
    mandelbrot(&photo_like, "1000x1000");
    for path in [boxed, detailed, photo_like] {
        let ours: Vec<u8> = rgb(&std::fs::read(&path).unwrap(), 48)
            .await
            .unwrap()
            .concat();
        let theirs = ffmpeg(&path, "scale=48:48:flags=area", "rgb24");
        let difference = mean_difference(&ours, &theirs);
        assert!(difference <= 1.0, "{path:?}: {difference}");
    }
}

/// Artwork comes out at the size ffmpeg made it, at least as close to the picture as ffmpeg's
/// JPEG was (`-q:v 3`, within half a dB), in no more than two and a half times its bytes.
/// ffmpeg's halved the colour's resolution (4:2:0) and this keeps it (4:4:4), so on a picture of
/// strong colours like this one ffmpeg's loses much more (about 28 to 30 dB against 37 to 40)
/// and is about half the size; on photos the two are about as close to the picture, this one
/// 1.2 to 1.6 times the bytes.
#[tokio::test]
async fn jpegs_are_ffmpegs_size_and_quality() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.png");
    mandelbrot(&path, "1280x720");
    let bytes = std::fs::read(&path).unwrap();
    for width in [342, 780, 1280] {
        let filter = format!("scale='min({width},iw)':-2:flags=lanczos");
        let ours = jpeg(&bytes, width).await.unwrap();
        let theirs = ffmpeg(&path, &filter, "mjpeg");
        let lossless = ffmpeg(&path, &filter, "rgb24");
        let (ours_decoded, theirs_decoded) = (
            decode(&ours).unwrap().into_rgb8(),
            decode(&theirs).unwrap().into_rgb8(),
        );
        assert_eq!(
            ours_decoded.dimensions(),
            theirs_decoded.dimensions(),
            "{width}"
        );
        let (ours_db, theirs_db) = (
            psnr(ours_decoded.as_raw(), &lossless),
            psnr(theirs_decoded.as_raw(), &lossless),
        );
        assert!(
            ours_db >= theirs_db - 0.5,
            "{width}: {ours_db} against {theirs_db}"
        );
        assert!(
            ours.len() * 2 <= theirs.len() * 5,
            "{width}: {} against {}",
            ours.len(),
            theirs.len()
        );
    }
}

#[tokio::test]
async fn an_image_too_large_is_refused_before_it_is_decoded() {
    let too_wide = png(&RgbImage::new(MAX_SIDE + 1, 1));
    // Sides within the limit, pixels over it (768 MiB).
    let too_many = claiming(small_jpeg(16, 16), 16_000, 16_000);
    // A bomb: a few hundred bytes that say they're 60,000 pixels square.
    let bomb = claiming(small_jpeg(16, 16), 60_000, 60_000);
    for (name, bytes) in [("wide", &too_wide), ("many", &too_many), ("bomb", &bomb)] {
        assert!(decode(bytes).is_err(), "{name}");
        assert!(jpeg(bytes, 342).await.is_err(), "{name}");
        assert!(grey(bytes, 64, 36).await.is_err(), "{name}");
    }
    // At the limit is read.
    let at_the_limit = png(&RgbImage::new(MAX_SIDE, 1));
    assert_eq!(decode(&at_the_limit).unwrap().width(), MAX_SIDE);
}

#[tokio::test]
async fn a_corrupt_image_is_an_error() {
    let whole = png(&RgbImage::from_pixel(64, 64, image::Rgb([200, 10, 10])));
    let half = whole[..whole.len() / 2].to_vec();
    let mut scrambled = small_jpeg(64, 64);
    scrambled.truncate(scrambled.len() / 3);
    scrambled.extend(std::iter::repeat_n(0xff, 64));
    for (name, bytes) in [
        ("empty", &b""[..]),
        ("text", &b"not an image"[..]),
        ("jpeg start only", &b"\xff\xd8\xff"[..]),
        ("half a png", &half),
        ("scrambled jpeg", &scrambled),
    ] {
        assert!(jpeg(bytes, 342).await.is_err(), "{name}");
        assert!(grey(bytes, 64, 36).await.is_err(), "{name}");
    }
    // A format the build doesn't read is an error too.
    assert!(decode(b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0").is_err());
}

#[test]
fn an_image_is_turned_upright_as_its_exif_says() {
    // A TIFF header and one entry: orientation 6, turned a quarter clockwise.
    let exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
    let mut out = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::set_exif_metadata(&mut encoder, exif).unwrap();
    image::ImageEncoder::write_image(
        encoder,
        RgbImage::new(40, 20).as_raw(),
        40,
        20,
        image::ExtendedColorType::Rgb8,
    )
    .unwrap();
    let upright = decode(&out).unwrap();
    assert_eq!((upright.width(), upright.height()), (20, 40));
}
