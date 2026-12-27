use super::*;

/// The start of a Windows program: "MZ", and its real header at 0x80.
pub(crate) fn program() -> Vec<u8> {
    let mut bytes = vec![0u8; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes
}

fn why(name: &str, contents: &[u8]) -> Option<(String, bool)> {
    let dir = tempfile::tempdir().unwrap();
    // As it's checked: under a part name that says nothing.
    let path = dir.path().join(".x.1.melete-part");
    std::fs::write(&path, contents).unwrap();
    wrong(name, &path).unwrap().map(|w| (w.why, w.risky))
}

#[test]
fn a_file_that_isnt_what_its_name_says_is_told() {
    for (name, contents, said, risky) in [
        ("Film.mkv", program(), "a program, not a video", true),
        (
            "Film.mp4",
            b"\x7fELF\x02\x01".to_vec(),
            "a program, not a video",
            true,
        ),
        (
            "Film.mkv",
            b"Rar!\x1a\x07\x01\0".to_vec(),
            "an archive, not a video",
            true,
        ),
        (
            "Film.avi",
            b"\x4c\0\0\0\x01\x14\x02\0..".to_vec(),
            "a shortcut, not a video",
            true,
        ),
        (
            "Film.mkv",
            b"\r\n<!DOCTYPE html><p>".to_vec(),
            "a web page, not a video",
            false,
        ),
        (
            "Film.en.srt",
            b"PK\x03\x04....".to_vec(),
            "an archive, not subtitles",
            true,
        ),
        (
            "Film.en.srt",
            b"#!/bin/sh\n".to_vec(),
            "a script, not subtitles",
            true,
        ),
        (
            "Film.en.srt",
            b"\x1a\x45\xdf\xa3".to_vec(),
            "a video or a sound file, not subtitles",
            false,
        ),
        ("cover.jpg", program(), "a program, not a picture", true),
        (
            "cover.jpg",
            b"<html>".to_vec(),
            "a web page, not a picture",
            false,
        ),
        (
            "01.flac",
            b"%PDF-1.7".to_vec(),
            "a PDF, not a sound file",
            false,
        ),
        ("Book.epub", program(), "a program, not a book", true),
        (
            "Book.pdf",
            b"PK\x03\x04....".to_vec(),
            "an archive, not a PDF",
            true,
        ),
        (
            "Disc.mkv",
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec(),
            "an installer or an office document, not a video",
            true,
        ),
    ] {
        assert_eq!(
            why(name, &contents),
            Some((format!("{name} is {said}"), risky))
        );
    }
}

#[test]
fn what_a_name_can_be_and_what_isnt_recognised_pass() {
    let picture = |b: &[u8]| b.to_vec();
    for (name, contents) in [
        ("Film.mkv", picture(b"\x1a\x45\xdf\xa3\x01")),
        // An MP4 named MKV plays: which container it is isn't this check's to say.
        ("Film.mkv", picture(b"\0\0\0\x20ftypisom")),
        ("Film.avi", picture(b"RIFF\x10\0\0\0AVI LIST")),
        ("Film.ts", picture(b"\x47\x40\x11\x10")),
        ("01.mp3", picture(b"\xff\xfb\x90\x64")),
        ("01.flac", picture(b"ID3\x04fLaC")),
        ("cover.jpg", picture(b"\x89PNG\r\n\x1a\n")),
        ("cover.webp", picture(b"RIFF\x10\0\0\0WEBPVP8 ")),
        ("cover.avif", picture(b"\0\0\0\x20ftypavif")),
        ("Book.epub", picture(b"PK\x03\x04")),
        ("Volume 01.cbr", picture(b"PK\x03\x04")),
        ("Book.pdf", picture(b"%PDF-1.7")),
        // Letters a program starts with, starting something else.
        (
            "Film.en.srt",
            picture(b"MZ\n00:00:01,000 --> 00:00:02,000\nHi\n"),
        ),
        ("notes.txt", program()),
    ] {
        assert_eq!(why(name, &contents), None, "{name}");
    }
}

#[test]
fn text_subtitles_are_timed_text_whatever_they_are_named() {
    let long = |start: &str| format!("{start}{}", "words and words\n".repeat(200)).into_bytes();
    let wide: Vec<u8> = std::iter::once(0xfeff)
        .chain("1\n00:00:01,000 --> 00:00:02,000\nHi\n".encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    for contents in [
        long("1\n00:00:01,000 --> 00:00:02,000\nHi\n"),
        long("WEBVTT\n\n"),
        long("[Script Info]\nTitle: x\n"),
        long("{10}{50}Hi\n"),
        wide,
        // An empty one is only that.
        b"1\n".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(why("Film.en.srt", &contents), None);
    }
    let not = |contents: Vec<u8>| {
        assert_eq!(
            why("Film.en.srt", &contents),
            Some((
                "Film.en.srt holds no timed lines, so it isn't subtitles".into(),
                false
            ))
        );
    };
    not(long(""));
    not(vec![0u8; 100]);
}

#[test]
fn subtitles_far_too_large_are_told() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("part");
    std::fs::write(&path, b"1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
    // Sparse: nothing of it is written.
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(65 << 20).unwrap();
    assert_eq!(
        wrong("Film.en.srt", &path).unwrap().unwrap().why,
        "Film.en.srt is 65 MB, far more than subtitles are"
    );
    // Drawn ones run larger.
    assert_eq!(wrong("Film.en.sup", &path).unwrap(), None);
}

#[test]
fn programs_shortcuts_and_scripts_beside_the_media_are_told() {
    let found = |paths: &[(&str, i64)]| risky_beside(paths.iter().copied());
    assert_eq!(
        found(&[("Film/Film.mkv", 9), ("Film/CD.lnk", 9)]).unwrap(),
        "it holds a shortcut, CD.lnk, which a film, music or a book never needs"
    );
    assert_eq!(
        found(&[("Film/Film.mkv.EXE", 9), ("Film/x/run.bat", 9)]).unwrap(),
        "it holds 2 programs, shortcuts or scripts (Film.mkv.EXE is a program), which a film, music or a book never needs"
    );
    // What releases ordinarily carry.
    assert_eq!(
        found(&[
            ("Film/Film.mkv", 9),
            ("Film/Film.nfo", 9),
            ("Film/read me.txt", 9),
            ("Film/Visit us.url", 9),
            ("Film/sample.mkv", 9),
            ("Film/RARBG_DO_NOT_MIRROR.exe", 99),
            ("Film/checksums.sfv", 9),
            ("Film/BDMV/JAR/00000.jar", 9),
        ]),
        None
    );
    assert!(found(&[("Film/RARBG_DO_NOT_MIRROR.exe", 40_000)]).is_some());
}
