//! Reading a music release name: what it's like (format, bitrate, bit depth,
//! source, year). Quality names follow Lidarr's ("FLAC", "FLAC 24bit", "MP3-320",
//! "MP3-VBR-V0"…), so profiles imported from it line up. A name that says nothing about its
//! format is "Unknown", which no profile should allow: guessing a format is how a lossy album
//! gets taken for a lossless one.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

#[cfg(test)]
mod arr_names;

/// Every quality, as Lidarr lists them. A profile can rank only these.
pub const QUALITIES: &[&str] = &[
    "Unknown",
    "MP3-008",
    "MP3-016",
    "MP3-024",
    "MP3-032",
    "MP3-040",
    "MP3-048",
    "MP3-056",
    "MP3-064",
    "MP3-080",
    "MP3-096",
    "MP3-112",
    "MP3-128",
    "MP3-160",
    "MP3-192",
    "MP3-224",
    "MP3-256",
    "MP3-320",
    "MP3-VBR-V0",
    "MP3-VBR-V2",
    "AAC-192",
    "AAC-256",
    "AAC-320",
    "AAC-VBR",
    "WMA",
    "OGG Vorbis Q5",
    "OGG Vorbis Q6",
    "OGG Vorbis Q7",
    "OGG Vorbis Q8",
    "OGG Vorbis Q9",
    "OGG Vorbis Q10",
    "WAV",
    "WavPack",
    "APE",
    "FLAC",
    "ALAC",
    "FLAC 24bit",
    "ALAC 24bit",
];

/// Where a release was ripped from, as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Web,
    Cd,
    Vinyl,
}

/// What a release's name says about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MusicRelease {
    /// One of [`QUALITIES`].
    pub quality: &'static str,
    /// The album's year, a bracketed one first; none when the name gives none.
    pub year: Option<i64>,
    /// Where it was ripped from; none when the name doesn't say.
    pub source: Option<Source>,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("only called with the literal patterns below, each valid as written")
}

static FLAC: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\bflac(?:[ -]?(?:16|24)(?:[ -]?bits?)?)?\b|webflac"));
static ALAC: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\balac\b"));
// Only as a tag: "APE" in capitals or in brackets, not an ape in a title.
static APE: LazyLock<Regex> = LazyLock::new(|| re(r"\bAPE\b|(?i)[\[(]ape[\])]"));
static WAVPACK: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bwavpack\b|\bWV\b"));
static WAV: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bwav\b"));
static HI_RES: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:flac ?)?24[ -]?bits?(?:\b|\d)|\b(?:flac ?)?24[-/ ]?(44|48|88|96|176|192)([.,]\d)?\b|\bflac24\b|\bflac 24(?:[\])]|\s?-\s?[a-z]|\s*$)|\bhi[- ]?res\b",
    )
});
static MP3: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bmp3\b"));
static AAC: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(aac|m4a)\b"));
static OGG: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(ogg|vorbis)\b"));
/// Vorbis's quality, which names seldom give ("OGG Q8", "Ogg/q8").
static VORBIS_LEVEL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bq(5|6|7|8|9|10)\b"));
/// Apple's shop sells 256 kbps, whatever else a name says.
static ITUNES_PLUS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bitunes plus\b"));
static WMA: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bwma\b"));
static V0: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bv0\b"));
static V2: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bv2\b"));
/// A bitrate that says it's one ("192 kbps").
static STATED_BITRATE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(320|256|224|192|160|128|112|96|80|64)(?:\s?[-/]\s?\d{2,3})?\s?(?:kbps|kbits?|kb/s|k)\b",
    )
});
/// A number that is a bitrate only right after a format ("MP3 96", "MP3 VBR 192"), and what
/// follows it, when it counts something else ("MP3 [320 MB]").
static BITRATE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:mp3|aac|m4a)[^a-z0-9]{1,3}(?:[cv]br[^a-z0-9]{1,3})?(320|256|224|192|160|128|112|96|80|64)\b(\s?(?:[mg]i?b|dpi|tracks?|songs?|x)\b)?",
    )
});
/// Or right before it ("192 MP3", "320 CBR MP3").
static BITRATE_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(320|256|224|192|160|128|112|96|80|64)[^a-z0-9]{1,3}(?:[cv]br[^a-z0-9]{1,3})?(?:mp3|aac|m4a)\b",
    )
});
/// One a name with a format can give anywhere; a lower one may be the title's ("Now 96"). Again
/// with what it counts instead.
static USUAL_BITRATE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(320|256|224|192|160|128)\b(\s?(?:[mg]i?b|dpi|tracks?|songs?|x)\b)?")
});
/// A bitrate in a name with no format, which must say so in full: "96k" may be a sample rate,
/// and "64K" a title.
static LONE_BITRATE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:320|256|224|192|160|128|112|96|80|64)\s?(?:kbps|kbits?|kb/s)\b|\b320k\b|[\[(]320[\])]|[\])] 320\s*$",
    )
});
/// Formats Melete has no quality for, and films, whose bitrate isn't an MP3's.
static OTHER_FORMAT: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:aac|m4a|m4b|ogg|vorbis|wma|opus|e?-?ac-?3|eac3|dts|mpc|musepack|mp2|atrac|atmos|aiff?|dsd\d*|dsf|tta|tak|shn|x26[45]|h ?26[45]|hevc|xvid|divx|(?:dvd|bd|br|web|hd)-?rip|blu-?ray|hdtv|\d{3,4}p)\b",
    )
});
/// What an MP3 was made from ("MP3 320 from FLAC").
static MADE_FROM: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:from|source|transcoded?)\W{1,3}(?:(?:web|cd|a) ?)?flac(?:[ -]?(?:16|24)(?:[ -]?bits?)?)?\b|\bflac(?:[ -]?(?:16|24)(?:[ -]?bits?)?)? source\b",
    )
});
static WEB: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bweb\b|webflac|\bweb-?dl\b"));
static CD: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bcd\b|\bcdrip\b|\bcdda\b"));
static VINYL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bvinyl\b|\bvinylrip\b"));
/// The years a collection covers ("Discography 1990-2020", "(1990-2020)"), none of them its own.
/// Elsewhere the first may be the title ("1984-2009").
static YEARS_COVERED: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:\bdiscogra\w+|\bcollection|\banthology|[\[(])\W{0,3}(?:19|20)\d\d ?[-–] ?(?:19|20)\d\d\b",
    )
});
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| re(r"[\[(]((?:19|20)\d\d)[\])]|\b((?:19|20)\d\d)\b"));

/// Reads what a release name says about itself.
pub fn parse(name: &str) -> MusicRelease {
    // Scene names separate words with dots and underscores.
    let name = name.replace(['_', '.'], " ");
    let name = if MP3.is_match(&name) {
        MADE_FROM.replace_all(&name, " ").into_owned()
    } else {
        name
    };
    let hi_res = HI_RES.is_match(&name);
    // Last of all the last bare number, since the title may have one of its own ("Now 96 [MP3 320]").
    let bitrate = || {
        STATED_BITRATE
            .captures(&name)
            .or_else(|| BITRATE.captures(&name).filter(|c| c.get(2).is_none()))
            .or_else(|| BITRATE_BEFORE.captures(&name))
            .or_else(|| {
                let bitrates = USUAL_BITRATE.captures_iter(&name);
                bitrates.filter(|c| c.get(2).is_none()).last()
            })
            .and_then(|c| c[1].parse::<u32>().ok())
    };
    // A bitrate with no format named is an MP3's; a lossless one has none to state.
    let lossy_only = LONE_BITRATE.is_match(&name) && !OTHER_FORMAT.is_match(&name) && !hi_res;
    let quality = if FLAC.is_match(&name) {
        if hi_res { "FLAC 24bit" } else { "FLAC" }
    } else if ALAC.is_match(&name) {
        if hi_res { "ALAC 24bit" } else { "ALAC" }
    } else if APE.is_match(&name) {
        "APE"
    } else if WAVPACK.is_match(&name) {
        "WavPack"
    } else if WAV.is_match(&name) {
        "WAV"
    } else if MP3.is_match(&name) || V0.is_match(&name) || V2.is_match(&name) || lossy_only {
        if V0.is_match(&name) {
            "MP3-VBR-V0"
        } else if V2.is_match(&name) {
            "MP3-VBR-V2"
        } else {
            match bitrate() {
                Some(320) => "MP3-320",
                Some(256) => "MP3-256",
                Some(224) => "MP3-224",
                Some(192) => "MP3-192",
                Some(160) => "MP3-160",
                Some(128) => "MP3-128",
                Some(112) => "MP3-112",
                Some(96) => "MP3-096",
                Some(80) => "MP3-080",
                Some(64) => "MP3-064",
                // An MP3 that doesn't say its bitrate could be anything.
                _ => "Unknown",
            }
        }
    } else if AAC.is_match(&name) {
        match bitrate() {
            _ if ITUNES_PLUS.is_match(&name) => "AAC-256",
            Some(320) => "AAC-320",
            Some(256) => "AAC-256",
            Some(192) => "AAC-192",
            _ => "AAC-VBR",
        }
    } else if OGG.is_match(&name) {
        // Vorbis names rarely give a level; the lowest is the safe reading.
        match VORBIS_LEVEL
            .captures(&name)
            .map(|c| c[1].to_owned())
            .as_deref()
        {
            Some("6") => "OGG Vorbis Q6",
            Some("7") => "OGG Vorbis Q7",
            Some("8") => "OGG Vorbis Q8",
            Some("9") => "OGG Vorbis Q9",
            Some("10") => "OGG Vorbis Q10",
            _ => "OGG Vorbis Q5",
        }
    } else if WMA.is_match(&name) {
        "WMA"
    } else {
        "Unknown"
    };
    let source = if VINYL.is_match(&name) {
        Some(Source::Vinyl)
    } else if WEB.is_match(&name) {
        Some(Source::Web)
    } else if CD.is_match(&name) {
        Some(Source::Cd)
    } else {
        None
    };
    // A bracketed year first: "(2016)" is the album's, a bare 1999 might be its title.
    let name = YEARS_COVERED.replace_all(&name, " ");
    let year = YEAR
        .captures_iter(&name)
        .find_map(|c| c.get(1))
        .or_else(|| YEAR.captures(&name).and_then(|c| c.get(2)))
        .and_then(|m| m.as_str().parse().ok());
    MusicRelease {
        quality,
        year,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> (&'static str, Option<i64>, Option<Source>) {
        let release = parse(name);
        (release.quality, release.year, release.source)
    }

    #[test]
    fn reads_formats_bit_depths_and_bitrates() {
        use Source::*;
        for (name, expected) in [
            (
                "Radiohead - OK Computer (1997) [FLAC]",
                ("FLAC", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) [FLAC 24-96]",
                ("FLAC 24bit", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer OKNOTOK (2017) 24bit Hi-Res FLAC",
                ("FLAC 24bit", Some(2017), None),
            ),
            (
                "Radiohead-OK_Computer-WEBFLAC-2016-GROUP",
                ("FLAC", Some(2016), Some(Web)),
            ),
            (
                "Radiohead-OK_Computer-(Remastered)-CD-FLAC-1997-GROUP",
                ("FLAC", Some(1997), Some(Cd)),
            ),
            (
                "Radiohead - OK Computer (1997) [Vinyl 24-192 FLAC]",
                ("FLAC 24bit", Some(1997), Some(Vinyl)),
            ),
            (
                "Radiohead - OK Computer (1997) ALAC",
                ("ALAC", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) [APE]",
                ("APE", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) Mp3 320kbps",
                ("MP3-320", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) [MP3 V0]",
                ("MP3-VBR-V0", Some(1997), None),
            ),
            (
                "Radiohead-OK_Computer-WEB-2016-GROUP V0",
                ("MP3-VBR-V0", Some(2016), Some(Web)),
            ),
            (
                "Radiohead - OK Computer (1997) [MP3 192]",
                ("MP3-192", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) MP3",
                ("Unknown", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) [AAC 256]",
                ("AAC-256", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) m4a",
                ("AAC-VBR", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997) [OGG]",
                ("OGG Vorbis Q5", Some(1997), None),
            ),
            (
                "Radiohead - OK Computer (1997)",
                ("Unknown", Some(1997), None),
            ),
        ] {
            assert_eq!(read(name), expected, "{name}");
        }
    }

    #[test]
    fn a_word_in_a_title_isnt_a_tag() {
        // "Ape" in a title isn't APE; a bare 1999 that is the title gives way to the bracketed year.
        assert_eq!(
            read("Planet of the Ape Kings - Ape (2001) [MP3 320]").0,
            "MP3-320"
        );
        assert_eq!(read("Prince - 1999 (1982) [FLAC]").1, Some(1982));
        assert_eq!(read("Prince - 1999 [FLAC]").1, Some(1999));
    }

    #[test]
    fn every_quality_it_reads_is_one_lidarr_knows() {
        for name in [
            "x FLAC 24bit",
            "x ALAC 24bit",
            "x WavPack",
            "x WAV",
            "x MP3 160",
            "x MP3 V2",
            "x AAC 320",
            "x AAC 192",
            "x WMA",
            "x MP3 64",
            "x MP3 96",
            "x MP3 112",
            "x MP3 224",
        ] {
            assert!(
                QUALITIES.contains(&parse(name).quality),
                "{name}: {}",
                parse(name).quality
            );
        }
    }
}
