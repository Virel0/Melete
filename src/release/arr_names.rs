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
