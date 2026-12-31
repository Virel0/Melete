//! Reads the release names Lidarr tests its own reader with (`tests/fixtures/arr_names/`, whose
//! README has the credit and the reasons).

use super::*;
use crate::album_search::mismatch;
use crate::search::comparable;

/// The rows of a file: every line but the heading, split at its tabs.
fn rows(file: &str) -> impl Iterator<Item = Vec<&str>> {
    file.lines().skip(1).map(|line| line.split('\t').collect())
}

/// The names Melete doesn't read as the row says, each with both readings.
fn misread(file: &str) -> Vec<String> {
    rows(file)
        .filter_map(|row| {
            let release = parse(row[0]);
            let read = match row[1] {
                "quality" => release.quality.to_owned(),
                "year" => release.year.map_or("-".into(), |y| y.to_string()),
                "album" if mismatch(row[0], row[3], row[4]).is_none() => "yes".into(),
                "album" => "no".into(),
                other => panic!("{other} is nothing to check"),
            };
            (read != row[2])
                .then(|| format!("{} ({})\n  is {}, was {read}", row[0], row[1], row[2]))
        })
        .collect()
}

#[test]
fn names_read_the_same_as_lidarr() {
    let same = include_str!("../../tests/fixtures/arr_names/music_same.tsv");
    assert_eq!(rows(same).count(), 162);
    let wrong = misread(same);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Names read another way on purpose, each with a reason the README explains.
#[test]
fn names_read_another_way_on_purpose() {
    let differs = include_str!("../../tests/fixtures/arr_names/music_differs.tsv");
    let readme = include_str!("../../tests/fixtures/arr_names/README.md");
    assert_eq!(rows(differs).count(), 10);
    let wrong = misread(differs);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for row in rows(differs) {
        let reason = format!("| `{}` |", row[6]);
        assert!(readme.contains(&reason), "{} has no reason", row[0]);
    }
}

/// Albums and artists whose name is only signs, which a comparison otherwise leaves out.
#[test]
fn names_made_of_signs() {
    let cases = [
        ("Artist - ? (2018) [FLAC]", "Artist", "?", true),
        ("Artist - 17 (2017) [FLAC]", "Artist", "?", false),
        ("Artist - + (2011) [MP3 320]", "Artist", "+", true),
        ("Some_Artist-+-CD-FLAC-2011-GRP", "Some Artist", "+", true),
        ("Artist - ÷ (Deluxe) (2017) [FLAC]", "Artist", "÷", true),
        ("Artist - x (2014) FLAC", "Artist", "+", false),
        ("Artist - Loose Change + Bonus FLAC", "Artist", "+", false),
        ("Artist - Album + Bonus FLAC", "Artist", "+", false),
        ("Artist - + ÷ = (2011-2021) [FLAC]", "Artist", "+", false),
        (
            "Artist - + / × / ÷ (2011-2017) [FLAC]",
            "Artist",
            "+",
            false,
        ),
        ("Artist - ÷ × = (2017-2021) [FLAC]", "Artist", "÷", false),
        (
            "Artist + Special Guests - Live (2015) [FLAC]",
            "Artist",
            "+",
            false,
        ),
        (
            "Artist + Bonus Tracks - Divide (2017) FLAC",
            "Artist",
            "+",
            false,
        ),
        ("Artist - + (Live) (2012) FLAC", "Artist", "+", false),
        ("??? - Album (2001) FLAC", "???", "Album", true),
        ("[FLAC] ??? - Album (2001)", "???", "Album", true),
        ("??? - ? (2001) FLAC", "???", "?", true),
        ("Artist - Album (2001) FLAC", "???", "Album", false),
        ("Bob - Hello !!! Album [FLAC]", "!!!", "Album", false),
        ("Artist - ( ) (2002) [FLAC]", "Artist", "( )", true),
        // A dash can't be told from what stands between two names.
        ("Artist - - (2002) [FLAC]", "Artist", "-", false),
    ];
    for (name, artist, album, taken) in cases {
        let why = mismatch(name, artist, album);
        assert_eq!(why.is_none(), taken, "{name}: {why:?}");
    }
}

#[test]
fn joined_letters_and_loose_accents_compare_equal() {
    for (one, other) in [
        ("Ænima", "Aenima"),
        ("Straße", "Strasse"),
        ("Cœur", "Coeur"),
        ("Þursaflokkurinn", "Thursaflokkurinn"),
        ("Beyonce\u{301}", "Beyoncé"),
        ("и\u{306}", "й"),
        ("e\u{302}\u{301}", "ế"),
    ] {
        assert_eq!(comparable(one), comparable(other), "{one}");
    }
}

/// A number is a bitrate, a bit depth or a year only where it can't be the title's.
#[test]
fn numbers_in_titles_stay_there() {
    for (name, quality, year) in [
        ("Hits 96 (2017) [MP3 320]", "MP3-320", Some(2017)),
        ("Hits 96 (2017) [MP3]", "Unknown", Some(2017)),
        ("Artist-182 - 320 (2001)", "Unknown", Some(2001)),
        ("Artist - 24 Hours FLAC", "FLAC", None),
        ("Artist - 24 Hours (2001) [FLAC16]", "FLAC", Some(2001)),
        ("Artist - Album (Vinyl 24 96)", "Unknown", None),
        ("Artist - Album (2001) [FLAC 16-44]", "FLAC", Some(2001)),
        ("Artist - Album (2003) 320 kbps & FLAC", "FLAC", Some(2003)),
        ("Artist - Album 128 kbps AAC", "AAC-VBR", None),
        ("Artist - Album (2003) 320kbps WMA", "WMA", Some(2003)),
        // Other formats, films, sample rates and titles.
        ("Artist - Album (2020) Opus 256 kbps", "Unknown", Some(2020)),
        ("Artist - Album (2020) [320] [Opus]", "Unknown", Some(2020)),
        (
            "Artist - Live (2010) DVDRip XviD AC3 320kbps",
            "Unknown",
            Some(2010),
        ),
        (
            "Artist - Live (2010) 1080p BluRay x264 DTS 320 kbps",
            "Unknown",
            Some(2010),
        ),
        ("Artist - Album (2020) [MPC 192kbps]", "Unknown", Some(2020)),
        ("Artist - Album (2020) [24-192k WEB]", "Unknown", Some(2020)),
        ("Artist - Album (2020) [24bit-96k]", "Unknown", Some(2020)),
        ("Artist - The 64K Question (2017)", "Unknown", Some(2017)),
        // The bitrate is the number beside the format, and the lower of two.
        (
            "Artist - Album (2001) 192 MP3 [320 MB]",
            "MP3-192",
            Some(2001),
        ),
        (
            "Artist - Album (2001) MP3 VBR 192 scans 320",
            "MP3-192",
            Some(2001),
        ),
        (
            "Artist - Album (2001) 192 VBR MP3 + Covers 320 dpi",
            "MP3-192",
            Some(2001),
        ),
        (
            "Artist - Album (2001) 320 CBR MP3 - 128 MB",
            "MP3-320",
            Some(2001),
        ),
        ("Artist - Album (2001) [96 MP3]", "MP3-096", Some(2001)),
        (
            "Artist - Album (2001) 192-320 kbps MP3",
            "MP3-192",
            Some(2001),
        ),
        ("Hits 96 MP3 320", "MP3-320", None),
        // Not 24 bits, and not lossless.
        ("Artist - Album (2001) [FLAC 24 Tracks]", "FLAC", Some(2001)),
        ("Artist - Live FLAC 24.12.1999", "FLAC", Some(1999)),
        ("Artist - Album (2001) [FLAC 24]", "FLAC 24bit", Some(2001)),
        (
            "Artist - Album (2001) [MP3 320] (from FLAC24)",
            "MP3-320",
            Some(2001),
        ),
        (
            "Artist - Album (2001) MP3 320 transcoded from FLAC16",
            "MP3-320",
            Some(2001),
        ),
        (
            "Artist - Album (2001) flac16 source MP3 320",
            "MP3-320",
            Some(2001),
        ),
        // A title that is a year, before the album's own.
        ("Artist-1984-2009-GRP", "Unknown", Some(1984)),
        ("Artist - Album [2001-2003] (2005) FLAC", "FLAC", Some(2005)),
        ("Artist - Live 1999-2000 (2001) FLAC", "FLAC", Some(2001)),
    ] {
        let release = parse(name);
        assert_eq!((release.quality, release.year), (quality, year), "{name}");
    }
}
