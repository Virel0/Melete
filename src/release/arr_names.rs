//! Reads the release names Sonarr and Radarr test their own readers with
//! (`tests/fixtures/arr_names/`, whose README has the credit and the reasons).

use super::*;

/// What a release holds, as the files write it.
fn written(episodes: &Episodes) -> String {
    match episodes {
        Episodes::None => "-".into(),
        Episodes::Standard { season, episodes } => format!("S{season} E{}", runs(episodes)),
        Episodes::Seasons(seasons) => format!("S{}", runs(seasons)),
        Episodes::SeasonPart { season, part } => format!("S{season} part {part}"),
        Episodes::CompleteSeries => "all seasons".into(),
        Episodes::Absolute(numbers) => format!("#{}", runs(numbers)),
        Episodes::Daily(date) => date.clone(),
    }
}

/// Numbers with each row of them shortened: "1-3,5".
fn runs(numbers: &[i64]) -> String {
    numbers
        .chunk_by(|a, b| *b == a + 1)
        .map(|run| match run {
            [one] => one.to_string(),
            _ => format!("{}-{}", run[0], run[run.len() - 1]),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The rows of a file: every line but the heading, split at its tabs.
fn rows(file: &str) -> impl Iterator<Item = Vec<&str>> {
    file.lines().skip(1).map(|line| line.split('\t').collect())
}

/// The names Melete doesn't read as the row says, each with both readings.
fn misread(file: &str) -> Vec<String> {
    rows(file)
        .filter_map(|row| {
            let release = parse(row[0]);
            let year = release.year.map_or("-".into(), |y| y.to_string());
            let read = [release.title, year, written(&release.episodes)];
            (read != row[1..4]).then(|| format!("{}\n  is {:?}, was {read:?}", row[0], &row[1..4]))
        })
        .collect()
}

#[test]
fn names_read_the_same_as_sonarr_and_radarr() {
    let same = include_str!("../../tests/fixtures/arr_names/same.tsv");
    assert_eq!(rows(same).count(), 578);
    let wrong = misread(same);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Titles with numbers of their own, which a wider reading of episodes must leave alone.
#[test]
fn numbers_in_titles_stay_there() {
    let cases = [
        (
            "Four.Seasons.2016.1080p.WEB-DL.H264-GRP",
            "Four Seasons",
            Some(2016),
            "-",
        ),
        ("10x10.2018.1080p.BluRay.x264-GRP", "10x10", Some(2018), "-"),
        (
            "Room.104.S02E05.1080p.WEB.H264-GRP",
            "Room 104",
            None,
            "S2 E5",
        ),
        (
            "[Group] Mob Psycho 100 [1080p]",
            "Mob Psycho 100",
            None,
            "-",
        ),
        ("[Group] 86 - 11 [1080p]", "86", None, "#11"),
        (
            "[Group] Show 2019 S2 - 05 [1080p]",
            "Show",
            Some(2019),
            "S2 E5",
        ),
        ("Show.S02.EXTRAS.1080p.BluRay.x264-GRP", "Show", None, "-"),
        (
            "Show.S01E10478.1080p.WEB.H264-GRP",
            "Show",
            None,
            "S1 E10478",
        ),
        ("Show - S01E05 - 06 Days Later 1080p", "Show", None, "S1 E5"),
        ("Show.S01E01Pilot.1080p.WEB.H264-GRP", "Show", None, "S1 E1"),
        // A codec, a picture's shape and an episode about another aren't more episodes.
        ("Show - S01E05 - x264", "Show", None, "S1 E5"),
        ("Show.S01E05-x265-GRP", "Show", None, "S1 E5"),
        ("Show - 1x02 - x264", "Show", None, "S1 E2"),
        ("Show.S04E02.4x3.DVDRip.XviD-GRP", "Show", None, "S4 E2"),
        ("Show.S16E05.16x9.HDTV.x264-GRP", "Show", None, "S16 E5"),
        ("Show - 04x01 - 4x4 Challenge", "Show", None, "S4 E1"),
        ("Show - S01E05 - S01E10 Recap", "Show", None, "S1 E5"),
        ("Show S01E01 - S01E08 1080p WEB", "Show", None, "S1 E1-8"),
        // A number in the episode's own name, or the title's.
        (
            "Detective Conan - 345 Head to Head - 2",
            "Detective Conan - 345 Head to Head",
            None,
            "-",
        ),
        (
            "[Group] Show - 05 The Battle - 2 [1080p]",
            "Show",
            None,
            "#5",
        ),
        (
            "[Group] Show - 100 Years Quest - 12 [1080p]",
            "Show - 100 Years Quest",
            None,
            "#12",
        ),
        (
            "[Group] Show - 2 - S01E05 [1080p]",
            "Show - 2",
            None,
            "S1 E5",
        ),
        // Openings, OVAs and films are numbered on their own.
        ("[Group] Show OVA [01][1080p]", "Show OVA [01]", None, "-"),
        (
            "[Group] Show [NCOP][01][1080p]",
            "Show [NCOP][01]",
            None,
            "-",
        ),
        (
            "[Group] Show ED 02 [ABCDEF12]",
            "Show ED 02 [ABCDEF12]",
            None,
            "-",
        ),
        // "e" is "and", and a number may count seasons, years or bits.
        (
            "Serie Stagione 1 e 2 ITA 1080p BluRay",
            "Serie",
            None,
            "S1-2",
        ),
        (
            "Top Gear - 4x4 - Special",
            "Top Gear - 4x4 - Special",
            None,
            "-",
        ),
        (
            "Friends (1994) - 10 Seasons 1080p",
            "Friends",
            Some(1994),
            "-",
        ),
        (
            "Toy Story (1995) - 25 Years 1080p",
            "Toy Story",
            Some(1995),
            "-",
        ),
        ("Show (2011) - 141 [1080p]", "Show", Some(2011), "#141"),
        ("Show S01 10 bit 1080p BluRay", "Show", None, "S1"),
        ("Movie.2020x858.x264-GRP", "Movie 2020x858", None, "-"),
        (
            "The.Theatrical.2013.1080p.BluRay-GRP",
            "The Theatrical",
            Some(2013),
            "-",
        ),
    ];
    for (name, title, year, episodes) in cases {
        let release = parse(name);
        let read = (
            release.title.as_str(),
            release.year,
            written(&release.episodes),
        );
        assert_eq!(read, (title, year, episodes.to_owned()), "{name}");
    }
}

/// Names read another way on purpose, each with a reason the README explains.
#[test]
fn names_read_another_way_on_purpose() {
    let differs = include_str!("../../tests/fixtures/arr_names/differs.tsv");
    let readme = include_str!("../../tests/fixtures/arr_names/README.md");
    assert_eq!(rows(differs).count(), 190);
    let wrong = misread(differs);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for row in rows(differs) {
        let reason = format!("| `{}` |", row[5]);
        assert!(readme.contains(&reason), "{} has no reason", row[0]);
    }
}

/// The names whose quality, languages or group isn't what the row says, each with both.
fn mistagged(file: &str) -> Vec<String> {
    rows(file)
        .filter_map(|row| {
            let release = parse(row[0]);
            let read = match row[1] {
                "quality" => release.quality(),
                "language" => release.languages.join(" "),
                "group" => release.group.unwrap_or_default(),
                other => panic!("{other} is no tag"),
            };
            let read = if read.is_empty() { "-".into() } else { read };
            (read != row[2])
                .then(|| format!("{} ({})\n  is {}, was {read}", row[0], row[1], row[2]))
        })
        .collect()
}

#[test]
fn tags_read_the_same_as_sonarr_and_radarr() {
    let same = include_str!("../../tests/fixtures/arr_names/tags_same.tsv");
    assert_eq!(rows(same).count(), 1007);
    let wrong = mistagged(same);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn tags_read_another_way_on_purpose() {
    let differs = include_str!("../../tests/fixtures/arr_names/tags_differs.tsv");
    let readme = include_str!("../../tests/fixtures/arr_names/README.md");
    assert_eq!(rows(differs).count(), 112);
    let wrong = mistagged(differs);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for row in rows(differs) {
        let reason = format!("| `{}` |", row[4]);
        assert!(readme.contains(&reason), "{} has no reason", row[0]);
    }
}

/// A language is a tag after a film's year, in a pack or at the end of an episode's name, not
/// where the name is about it.
#[test]
fn languages_in_an_episodes_name() {
    let cases: [(&str, &[&str]); 28] = [
        ("Show.S01E05.The.German.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.Pardon.My.French.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.The.Italian.Job.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.The.Fat.Cat.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.DE.BEERS.1080p.WEB.H264-GRP", &[]),
        (
            "Show.S01E05.Kapitel.Eins.German.1080p.WEB.H264-GRP",
            &["de"],
        ),
        ("Show.S01E05.Name.Danish.720p.HDTV.x264-GRP", &["da"]),
        ("Show.S01E05.Name.PL.1080p.WEB.H264-GRP", &["pl"]),
        ("Show.S01.Danish.1080p.WEB.H264-GRP", &["da"]),
        ("The.Danish.Girl.2015.1080p.BluRay.x264-GRP", &[]),
        ("Movie.2019.Swedish.1080p.BluRay.x264-GRP", &["sv"]),
        // Subtitles, and sounds and groups that look like a language.
        ("Movie.2019.Swedish.Subs.1080p.BluRay.x264-GRP", &[]),
        ("Movie.2019.1080p.BluRay.x264.JPN.EN.Subs-GRP", &["ja"]),
        ("Movie.2019.1080p.BluRay.DTS-ES.x264-GRP", &[]),
        ("Movie.2019.1080p.WEB-DL.DDP5.1.H.264-ES", &[]),
        // A dub into another language isn't one into English.
        ("Movie.2019.German.Dubbed.1080p.BluRay.x264-GRP", &["de"]),
        ("Movie.2019.1080p.WEB.DUB-PL.x264-GRP", &["pl"]),
        ("Movie.2019.Dubbed.1080p.WEB.x264-GRP", &["en"]),
        ("[Group] Show (1080p ENG-ITA) Multisub x264", &["en", "it"]),
        ("Show.S01E05.Titel.German.Dub.1080p.WEB.x264-GRP", &["de"]),
        ("Show.S01E05.Titel.Polish.Lek.1080p.H264-GRP", &["pl"]),
        ("Show.S01E05.Rub.a.Dub.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.Going.Dutch.1080p.WEB.H264-GRP", &[]),
        ("Show.S01E05.Spanish.101.1080p.WEB.H264-GRP", &[]),
        ("Show.S01.The.Fat.Cat.1080p.WEB.H264-GRP", &[]),
        // The site a release was posted on isn't a language.
        ("Movie.2019.1080p.BluRay.x264-GRP[site.RU]", &[]),
        ("Movie.2019.1080p.BluRay.x264-GRP [SITE.RU]", &[]),
        ("Movie.2019.1080p.BluRay.DTS-HD.MA.ES.6.1.x264-GRP", &[]),
    ];
    for (name, languages) in cases {
        assert_eq!(parse(name).languages, languages, "{name}");
    }
}

/// "WEB DL" is a stream, "German DL" the original and a dub: only the second may be taken for
/// the original.
#[test]
fn a_stream_isnt_two_languages() {
    for (name, dual) in [
        ("Movie.2019.FRENCH.WEB.DL.1080p.x264-GRP", false),
        ("Movie 2019 German WEB DL 1080p H 264-GRP", false),
        ("Movie 2019 German Web DL 1080p H 264-GRP", false),
        ("Show S01 Italian WEB DL 1080p-GRP", false),
        ("Show S01E05 Titel German WEB DL 1080p-GRP", false),
        ("Movie.2019.German.DL.1080p.BluRay.x264-GRP", true),
        ("Movie.2019.German.DTSHD.DL.1080p.BluRay.x264-GRP", true),
        (
            "Movie.2019.German.TrueHD.Atmos.DL.1080p.BluRay.x264-GRP",
            true,
        ),
    ] {
        let release = parse(name);
        assert_eq!(release.languages.len(), 1, "{name}");
        assert_eq!(release.dual_audio, dual, "{name}");
    }
}

/// What's heard, then what's only written, whichever language says "subtitles".
#[test]
fn subtitles_arent_heard() {
    let cases: [(&str, &[&str], &[&str]); 16] = [
        ("[Group] Show - 05 [JAP][Sub ITA] [1080p]", &["ja"], &["it"]),
        (
            "Movie (2019) (Korean) (English Subtitles) 1080p WEB-DL",
            &["ko"],
            &["en"],
        ),
        (
            "Movie.2019.English.Subtitles.1080p.WEB-DL.x264-GRP",
            &[],
            &["en"],
        ),
        (
            "Movie.2019.Eng.Softsubs.1080p.WEB-DL.x264-GRP",
            &[],
            &["en"],
        ),
        (
            "Movie.2019.English.Hardsub.1080p.WEB-DL.x264-GRP",
            &[],
            &["en"],
        ),
        ("Movie 2019 Napisy PL 1080p BluRay x264-GRP", &[], &[]),
        ("Movie (2019) 1080p CZ titulky", &[], &[]),
        ("Movie (2019) 1080p Subtitulado Español", &[], &["es"]),
        ("Movie (2019) 1080p Subtítulos en Español", &[], &["es"]),
        ("Movie.2019.1080p.WEB-DL.Subs.EN.FR.DE.x264-GRP", &[], &[]),
        ("Movie (2019) 1080p WEB-DL [Subs: EN FR ES]", &[], &[]),
        (
            "Movie (2019) 1080p WEB-DL [Subs: English, French]",
            &[],
            &["en", "fr"],
        ),
        (
            "[Group] Show - 05 [1080p][ENG][SPA][Multi Subs]",
            &[],
            &["en", "es"],
        ),
        // The languages before the last may be dubs.
        (
            "Movie 2019 1080p WEB-DL Hindi Eng Sub x264-GRP",
            &["hi"],
            &["en"],
        ),
        ("Movie 2019 1080p WEB-DL Rus Eng Sub", &["ru"], &["en"]),
        (
            "Movie 2019 1080p BluRay x264 ITA ENG SUB ENG-GRP",
            &["en", "it"],
            &["en"],
        ),
    ];
    for (name, heard, written) in cases {
        let release = parse(name);
        assert_eq!(release.languages, heard, "{name}");
        assert_eq!(release.subtitles, written, "{name}");
    }
}

/// A tag at the end of a name's brackets isn't who made it.
#[test]
fn a_last_tag_isnt_a_group() {
    for name in [
        "Movie (2019) (1080p BluRay x265 AMZN)",
        "Movie (2019) [1080p 8 GB]",
        "Movie (2019) (1080p x265 60fps)",
        "Movie (2019) [1080p BluRay x265 6CH]",
        "Movie (2019) [1080p BluRay English Subtitles]",
        "Movie (2019) [BluRay 1080p Remastered]",
        "Movie 2019 1080p WEB-DL - English",
    ] {
        assert_eq!(parse(name).group, None, "{name}");
    }
    let signed = parse("Movie (2019) (1080p BluRay x265 10bit AAC 5.1 Encoder)");
    assert_eq!(signed.group.as_deref(), Some("Encoder"));
}

#[test]
fn qualities_named_in_other_words() {
    let cases = [
        ("Movie.2019.HDCAMRip.1080p.x264-GRP", "CAM"),
        ("Movie.2019.1080p.HDTSRip.x264-GRP", "TELESYNC"),
        ("Movie.2019.HQTS.1080p.x264-GRP", "TELESYNC"),
        ("Movie.2019.PreDVDRip.1080p.x264-GRP", "TELESYNC"),
        ("Movie.2019.HD-TCRip.1080p.x264-GRP", "TELECINE"),
        ("Movie.2019.WEBSCR.1080p.x264-GRP", "DVDSCR"),
        ("Movie.2019.HD.DVDRip.x264-GRP", "DVD"),
        (
            "Movie.2019.MULTi.UNTOUCHED.1080p.BluRay.x264-GRP",
            "Bluray-1080p",
        ),
        (
            "Movie (2010) BDRip 1080p AC3 ITA DTS ENG untouched",
            "Bluray-1080p",
        ),
        ("Show.S01.COMPLETE.1080p.BluRay.x264-GRP", "Bluray-1080p"),
        ("Movie.2019.1080p.WEB-DL.H264.REMUX-GRP", "WEBDL-1080p"),
        ("Movie.2005.BDRip.XviD-GRP", "Bluray-480p"),
        ("Movie.2019.BDRip.x265.10bit-GRP", "Bluray-1080p"),
        ("Show.S01E05.1080p.WEB-DL.H.264-BD", "WEBDL-1080p"),
        ("Show.S01E05.720p.HDTV.x264-FHD", "HDTV-720p"),
    ];
    for (name, quality) in cases {
        assert_eq!(parse(name).quality(), quality, "{name}");
    }
}
