use super::testing::{ENCRYPTED, pdf, pdf_of, pdf_with_info, renderer};
use super::*;

#[test]
fn pages_are_measured_and_drawn_in_a_process_of_their_own() {
    let two = pdf(&[(600, 800), (800, 600)]);
    assert_eq!(
        sizes(&renderer(), two.clone()).unwrap(),
        [(600.0, 800.0), (800.0, 600.0)]
    );
    let ppm = page(&renderer(), two.clone(), 0, (u32::MAX, 1600)).unwrap();
    let size = imagesize::blob_size(&ppm).ok();
    assert!(ppm.starts_with(b"P6\n1200 1600\n255\n"), "{size:?}");
    // The square in the corner is black, the page white.
    let pixels = &ppm[b"P6\n1200 1600\n255\n".len()..];
    assert_eq!(pixels.len(), 1200 * 1600 * 3);
    assert_eq!(&pixels[..3], [255, 255, 255]);
    let bottom_left = (1599 * 1200) * 3;
    assert_eq!(&pixels[bottom_left..bottom_left + 3], [0, 0, 0]);
    assert!(page(&renderer(), two, 2, (100, 100)).is_err());
}

#[test]
fn a_file_that_isnt_a_pdf_is_an_error_not_a_crash() {
    let err = sizes(&renderer(), b"%PDF-1.7 and nothing else".to_vec()).unwrap_err();
    assert!(format!("{err:#}").contains("can't be read"), "{err:#}");
    let dir = tempfile::tempdir().unwrap();
    assert!(read(&dir.path().join("missing.pdf")).is_err());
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
    let err = sizes(&renderer(), pdf(&vec![(10, 10); MOST_PAGES + 1])).unwrap_err();
    assert!(
        format!("{err:#}").contains("more than 5000 pages"),
        "{err:#}"
    );
}

#[test]
fn the_reader_writes_nothing_but_the_page_to_its_output() {
    // A path out to a number too large for a float is NaN once it's placed on the page, and
    // the drawing library warns about it: the warning mustn't reach the page.
    let huge = "9".repeat(400);
    let nan = pdf_of(
        &[(600, 800)],
        &format!("0 0 0 rg 0 0 m {huge} {huge} l 0 {huge} l h f 0 0 10 10 re f"),
    );
    let ppm = page(&renderer(), nan, 0, (300, 400)).unwrap();
    let header = b"P6\n300 400\n255\n";
    assert!(
        ppm.starts_with(header),
        "{:?}",
        String::from_utf8_lossy(&ppm[..ppm.len().min(200)])
    );
    assert_eq!(ppm.len(), header.len() + 300 * 400 * 3);
}

#[test]
fn only_a_pdf_that_cant_be_read_is_unreadable_not_a_reader_that_failed() {
    // Not a PDF, or no such page: the same answer every time.
    for err in [
        sizes(&renderer(), b"%PDF-1.7 broken".to_vec()).unwrap_err(),
        page(&renderer(), pdf(&[(600, 800)]), 3, (100, 100)).unwrap_err(),
    ] {
        assert!(unreadable(&err), "{err:#}");
    }
    // Out of time, killed, or stopped some other way: may go another way next time.
    let sh = Path::new("/bin/sh");
    let quick = Duration::from_millis(300);
    for (script, says) in [
        ("sleep 5", "longer than"),
        ("kill -9 $$", "stopped"),
        ("exit 1", "stopped"),
    ] {
        let err = run(sh, &["-c", script], b"%PDF".to_vec(), quick).unwrap_err();
        assert!(!unreadable(&err), "{script}: {err:#}");
        assert!(format!("{err:#}").contains(says), "{script}: {err:#}");
    }
    // The reader saying so is what makes a PDF unreadable.
    let err = run(
        sh,
        &["-c", "cat >/dev/null; exit 2"],
        vec![b' '; 1 << 20],
        quick,
    )
    .unwrap_err();
    assert!(unreadable(&err), "{err:#}");
}

#[test]
fn an_encrypted_pdf_is_never_read_whatever_its_password() {
    // hayro alone would open it with the empty password.
    assert!(hayro::hayro_syntax::Pdf::new(ENCRYPTED.to_vec()).is_ok());
    assert!(encrypted(ENCRYPTED));
    let err = sizes(&renderer(), ENCRYPTED.to_vec()).unwrap_err();
    assert!(unreadable(&err), "{err:#}");
    assert!(format!("{err:#}").contains("encrypted"), "{err:#}");
    // However the name is spelt.
    let escaped = String::from_utf8_lossy(ENCRYPTED).replace("/Encrypt ", "/Encr#79pt ");
    assert!(encrypted(escaped.as_bytes()));
    assert!(encrypted(b"<</Encrypt\n5 0 R>>"));
    assert!(encrypted(b"/#45ncrypt<<>>"));
    // Other names aren't it, nor is a PDF without it.
    for plain in [
        &b"/EncryptMetadata false /Encrypted /Encryp /XEncrypt"[..],
        &pdf(&[(600, 800)]),
    ] {
        assert!(!encrypted(plain), "{}", String::from_utf8_lossy(plain));
    }
}

#[test]
fn a_pdfs_title_and_author_are_read_in_a_process_of_its_own() {
    // The title in UTF-16 after its byte order mark, the author as plain bytes.
    let dune = pdf_with_info(
        "/Title <FEFF00440075006E0065003A00200041002004E3> /Author (Frank   Herbert)",
    );
    assert_eq!(
        info(&renderer(), dune).unwrap(),
        (
            Some("Dune: A \u{4e3}".to_owned()),
            Some("Frank Herbert".to_owned())
        )
    );
    assert_eq!(info(&renderer(), pdf(&[(600, 800)])).unwrap(), (None, None));
    assert!(info(&renderer(), b"%PDF-1.7 and nothing else".to_vec()).is_err());
    assert_eq!(pdf_text(b"\xFE\xFF\x00D\x00u\x00n\x00e"), "Dune");
    assert_eq!(pdf_text(b" Caf\xE9\n  au lait "), "Caf\u{e9} au lait");
}
