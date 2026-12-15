use super::testing::{pdf, renderer};
use super::*;

#[test]
fn pages_are_measured_and_drawn_in_a_process_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, pdf(&[(600, 800), (800, 600)])).unwrap();
    assert_eq!(
        sizes(&renderer(), &path).unwrap(),
        [(600.0, 800.0), (800.0, 600.0)]
    );
    let ppm = page(&renderer(), &path, 0, (u32::MAX, 1600)).unwrap();
    let size = imagesize::blob_size(&ppm).ok();
    assert!(ppm.starts_with(b"P6\n1200 1600\n255\n"), "{size:?}");
    // The square in the corner is black, the page white.
    let pixels = &ppm[b"P6\n1200 1600\n255\n".len()..];
    assert_eq!(pixels.len(), 1200 * 1600 * 3);
    assert_eq!(&pixels[..3], [255, 255, 255]);
    let bottom_left = (1599 * 1200) * 3;
    assert_eq!(&pixels[bottom_left..bottom_left + 3], [0, 0, 0]);
    assert!(page(&renderer(), &path, 2, (100, 100)).is_err());
}

#[test]
fn a_file_that_isnt_a_pdf_is_an_error_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, b"%PDF-1.7 and nothing else").unwrap();
    let err = sizes(&renderer(), &path).unwrap_err();
    assert!(format!("{err:#}").contains("can't be read"), "{err:#}");
    assert!(sizes(&renderer(), &dir.path().join("missing.pdf")).is_err());
}

#[test]
fn pages_are_drawn_within_the_pixels_allowed() {
    // A huge page asked for at its largest is drawn smaller.
    let s = scale(14_400.0, 14_400.0, (u32::MAX, u32::MAX));
    assert!((14_400.0 * s).powi(2) <= MOST_PIXELS + 1.0, "{s}");
    assert!((scale(600.0, 800.0, (u32::MAX, 1600)) - 2.0).abs() < 1e-9);
    assert!((scale(600.0, 800.0, (300, u32::MAX)) - 0.5).abs() < 1e-9);
}

#[test]
fn a_pdf_with_too_many_pages_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    std::fs::write(&path, pdf(&vec![(10, 10); MOST_PAGES + 1])).unwrap();
    let err = sizes(&renderer(), &path).unwrap_err();
    assert!(
        format!("{err:#}").contains("more than 5000 pages"),
        "{err:#}"
    );
}
