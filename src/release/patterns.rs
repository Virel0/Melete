//! The patterns a release name is read with: separators, tokens, languages, and the regexes for
//! episodes, seasons, groups and tags.

use super::*;

/// Separators between words in a release name.
pub(super) fn is_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '.' | '_' | '-' | '[' | ']' | '(' | ')' | '{' | '}' | ',' | '+' | '/' | '~'
    )
}

/// A feature regex: `pattern` standing alone between separators.
pub(super) fn token(pattern: &str) -> Regex {
    Regex::new(&format!(
        r"(?i)(?:^|[\s._\-\[\](){{}},+/~])(?:{pattern})(?:$|[\s._\-\[\](){{}},+/~])"
    ))
    // `pattern` is always built from the literals in this file, which the tests all use.
    .expect("valid pattern")
}

macro_rules! tokens {
    ($($name:ident = $pattern:expr;)*) => {
        $(pub(super) static $name: LazyLock<Regex> = LazyLock::new(|| token($pattern));)*
    };
}

pub(super) const CH: &str = r"(?:[\s.]?[1-9][\s.][01])?";
/// A source written against the resolution ("BD1080p", "[Bluray720p]").
const ON: &str = r"(?:blu-?ray|bd|web-?dl|web-?rip|web|hdtv|hd|uhd)?";
/// Subtitles, in the languages names say it in.
const SUBTITLED: &str = r"(?:soft|hard)?-?sub(?:s|bed|titles?|titled)?|napisy|titulky|subtitulad[oa]s?|subt[ií]tulos|legendas|legendad[oa]s?|untertitel|sottotitoli";
/// Streaming services named with a picture size ("AmazonHD", "NetflixUHD").
const SERVICE: &str = r"(?:amazon|netflix|itunes|disney|hbomax|maxdome|web)(?:sd|hd|uhd)";

tokens! {
    // Strong: these end a title wherever they appear.
    R2160 = &format!(r"{ON}2160p|3840x2160");
    R1080 = &format!(r"{ON}1080[pi]|1920x1080|1440p|4kto1080p");
    R720 = &format!(r"{ON}720p|1280x720|960p");
    R576 = &format!(r"{ON}576[pi]");
    R480 = &format!(r"{ON}480[pi]|640x480|848x480|360p|540p");
    REMUX = r"(?:bd|uhd)?-?remux";
    BLURAY = r"(?:m|uhd-?)?blu[\s._-]?ray(?:\d{3,4}p)?|bdrip|brrip|bdmux|bdlight|bdfull|bdiso|uhd-?bd(?:rip)?|uhd2bd|bd-?(?:25|50|66|100)|hd[\s._-]?dvd|hd-?dvdrip";
    WEBRIP = r"web-?rip|webmux|web-?dl-?rip";
    WEBDL = &format!(r"web-?dl|{SERVICE}");
    HDTV = r"hdtv|pdtv|dsr|tvrip|sdtv";
    DVDRIP = r"dvd-?rip|(?:\dx?)?dvd[59]|m?dvd-?r";
    CAMRIP = r"hd-?cam(?:-?rip)?|cam-?rip|hq-?cam|new-?cam";
    TELESYNCS = r"telesynch?|h[dq]-?ts(?:-?rip)?|ts-?rip|p(?:re)?-?dvd(?:-?rip)?";
    TELECINES = r"telecine|hd-?tc(?:-?rip)?|tc-?rip";
    SCREENERS = r"(?:dvd|bd|web|hd)-?scr|(?:dvd-?)?screener";
    H264 = r"x264|h[\s.]?264|avc";
    H265 = r"x265|h[\s.]?265|hevc";
    // Named in letters, which a group's name may be too ("720p.HDTV.x264-FHD").
    FHD = r"fhd";
    // Weak: only once the title is over.
    R4K = r"4k|uhd";
    BDRIP = r"bdrip|brrip";
    BD = r"bd(?:\d{3,4}p)?";
    WEB = r"web|amzn|nf|dsnp|hmax|max|atvp|pcok|hulu|itunes|cr|stan|it";
    DVD = r"dvd|ntsc|pal";
    CAM = r"cam";
    TELESYNC = r"ts";
    TELECINE = r"tc";
    SCREENER = r"scr";
    HDRIP = r"hdrip";
    COMPLETE = r"complete";
    DISC_SIZE = r"bd-?(?:25|50|66|100)";
    DVD_DISC = r"m?dvd-?r|(?:\dx?)?dvd[59]";
    DISC_CODEC = r"avc|vc-?1|mpeg-?2";
    ISO = r"iso|bdiso|bdfull";
    UNTOUCHED = r"untouched";
    ENCODER = r"x26[45]";
    DOLBY_VISION = r"dv|dovi|dolby[\s._-]?vision";
    HDR10_PLUS = r"hdr10\+|hdr10plus|hdr10p";
    HDR10 = r"hdr10|hdr";
    HLG = r"hlg";
    AV1 = r"av1";
    XVID = r"xvid|divx";
    MPEG2 = r"mpeg-?2";
    TRUEHD = &format!(r"truehd{CH}");
    ATMOS = &format!(r"atmos{CH}|ddpa{CH}");
    DTS_X = &format!(r"dts[\s._-]?x{CH}");
    DTS_HRA = &format!(r"dts[\s._-]?hd[\s._-]?hra{CH}|dts[\s._-]?hra{CH}");
    DTS_HD = &format!(r"dts[\s._-]?hd(?:[\s._-]?ma)?{CH}|dts[\s._-]?ma{CH}");
    DTS = &format!(r"dts{CH}");
    EAC3 = &format!(r"ddpa?{CH}|dd\+{CH}|e-?ac-?3{CH}");
    AC3 = &format!(r"dd{CH}|ac-?3{CH}|dolby[\s._-]?digital");
    AAC = &format!(r"aac{CH}");
    FLAC = &format!(r"flac{CH}");
    OPUS = &format!(r"opus{CH}");
    PCM = &format!(r"l?pcm{CH}");
    MP3 = r"mp3";
    DUAL_AUDIO = r"dual[\s._-]?audio|dual";
    DUAL_LANGUAGE = r"(?:german|french|italian|spanish)(?:[\s._-](?:dubbed|synced|e?ac3d?|ddp?(?:\d{2})?|dts(?:hd|d)?|truehd|atmos|opus|aac|\d)){0,5}[\s._-]dl|dl[\s._-]audio";
    MULTI_SUBS = r"multi[\s._-]?subs?|multisubs?|multiple[\s._-]?subtitles?";
    MULTI = r"multi|multi[\s._-]?audio";
    VOSTFR = r"vostfr|subfrench|subfr";
    HARDSUB = r"hardsubs?|hc|hardcoded|hardcoded[\s._-]?subs?|korsubs?";
    ENGLISH_DUB = r"english[\s._-]?dub(?:bed)?|eng[\s._-]?dub";
    DUB = r"dub(?:bed)?";
    LANGUAGE_WORD = &format!(r"multi-?subs?|{SUBTITLED}|dub(?:bed)?|audio|dl|multi|lek");
}

/// Languages by name, as (pattern, ISO 639-1): every language Radarr and Sonarr know, by full
/// name and the tags scene names use. Regional variants come before their language, and a
/// match is taken out before the next is looked for, so "POR-BR" isn't Portuguese as well.
pub(super) const LANGUAGE_NAMES: &[(&str, &str)] = &[
    (r"english|eng|ingl[eé]s|ing", "en"),
    (r"japanese|jpn|jap|jp", "ja"),
    (r"french|truefrench|vff|vfq|vf2|vfi|vf|fra|fre", "fr"),
    (r"german|ger|deutsch|swiss[\s._-]?german", "de"),
    (r"brazilian|pt[\s._-]?br|por[\s._-]?br|dublado", "pt-br"),
    (r"latino|spa[\s._-]la|es[\s._-]la|latam", "es-419"),
    (r"spanish|spa|esp|castellano|español", "es"),
    (r"italian|ita", "it"),
    (r"korean|kor", "ko"),
    (
        r"chinese|chi|chs|cht|mandarin|cantonese|国语(?:音轨|配音)?|國語|粤语|粵語",
        "zh",
    ),
    (r"russian|rus", "ru"),
    (r"portuguese|por", "pt"),
    (r"hindi|hin", "hi"),
    (r"flemish", "nl-be"),
    (r"dutch|nld", "nl"),
    (
        r"polish|(?:pl[\s._-]?(?:dub|lek)|(?:dub|lek)[\s._-]?pl)|pol",
        "pl",
    ),
    (r"swedish|swe", "sv"),
    (r"danish", "da"),
    (r"norwegian|nor", "no"),
    (r"finnish", "fi"),
    (r"icelandic", "is"),
    (r"turkish", "tr"),
    (r"greek", "el"),
    (r"hungarian|hun(?:[\s._-]?dub(?:bed)?)?", "hu"),
    (r"hebrew|heb(?:[\s._-]?dub(?:bed)?)?", "he"),
    (r"lithuanian", "lt"),
    (r"latvian|lav", "lv"),
    (r"estonian", "et"),
    (r"czech|cze", "cs"),
    (r"slovak", "sk"),
    (r"slovenian", "sl"),
    (r"croatian|hrv", "hr"),
    (r"serbian|srb", "sr"),
    (r"bosnian", "bs"),
    (r"bulgarian|bg[\s._-]?audio", "bg"),
    (r"romanian|rum|ro[\s._-]?dub(?:bed)?", "ro"),
    (r"ukrainian|ukr", "uk"),
    (r"arabic|ara", "ar"),
    (r"persian|farsi", "fa"),
    (r"thai", "th"),
    (r"vietnamese|vie", "vi"),
    (r"indonesian", "id"),
    (r"bengali", "bn"),
    (r"tamil", "ta"),
    (r"telugu", "te"),
    (r"kannada", "kn"),
    (r"malayalam", "ml"),
    (r"marathi", "mr"),
    (r"macedonian", "mk"),
    (r"albanian", "sq"),
    (r"afrikaans", "af"),
    (r"georgian", "ka"),
    (r"mongolian|khalkha", "mn"),
    (r"romans(?:h|ch)|rumantsch", "rm"),
    (r"tagalog|filipino", "tl"),
    (r"urdu", "ur"),
    (r"catal[aà]n?|catalán|cat", "ca"),
    (r"irish|gaeilge", "ga"),
    (r"gujarati", "gu"),
    (r"punjabi", "pa"),
    (r"azerbaijani", "az"),
    (r"uzbek", "uz"),
];

/// Languages by their country's or ISO 639-1 code, which only counts in capitals and among the
/// tags: "it", "no" and "nl" mean too much else.
pub(super) const LANGUAGE_CODES: &[(&str, &str)] = &[
    ("EN", "en"),
    ("FR", "fr"),
    ("ES", "es"),
    ("DE", "de"),
    ("JA", "ja"),
    ("RU", "ru"),
    ("PL", "pl"),
    ("CZ", "cs"),
    ("SK", "sk"),
    ("HU", "hu"),
    ("RO", "ro"),
    ("BG", "bg"),
    ("LT", "lt"),
    ("LV", "lv"),
    ("UA", "uk"),
    ("KA", "ka"),
];
/// "[Subs: English, French]".
pub(super) static SUBTITLE_BRACKET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)[\[(]\s*(?:{SUBTITLED})[\s:._-][^\])]*[\])]"))
        .expect("a valid pattern")
});
/// Codes listed as subtitles: "EN+ES Subs", "SUB-PL", "Subs: EN FR DE", "ENSub". Not "WEB-DL
/// Subs", whose "DL" is no code.
pub(super) static CODES_OF_SUBTITLES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"\b(?:(?:(?:[A-CE-Z][A-Z]|D[A-KM-Z])[\s._+,/-]+)+(?i:{SUBTITLED})|[A-Z]{{2}}(?i:subs?|subbed)|(?i:{SUBTITLED}):?[\s._-]?[A-Z]{{2}}(?:[\s._+,/-]+[A-Z]{{2}})*)\b",
    ))
    .expect("a valid pattern")
});
/// "DTS-ES", a sound format rather than Spanish.
pub(super) static DTS_ES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bdts(?:[\s._-]?hd)?(?:[\s._-]?ma)?[\s._-]es\b").expect("a valid pattern")
});
/// What a name ends with after its last dash, and a site: "-GROUP", "-[SITE.LT]", "-GROUP[site.ru]".
pub(super) static LAST_DASH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-(?:\[[^\]]*\]|[^\s\-.]+)$|(?:-[^\s\-.\[]+)?\s?\[[^\s\]]+\.[A-Za-z]{2,}\]$")
        .expect("a valid pattern")
});
/// A language's whole name, which counts as a tag in any case where a title can't be.
pub(super) static LANGUAGE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    let names: Vec<&str> = LANGUAGE_NAMES.iter().map(|(names, _)| *names).collect();
    Regex::new(&format!(r"(?i)^(?:\dx)?(?:{})$", names.join("|"))).expect("a valid pattern")
});
/// Words an episode's name puts before a language it's about: "The German", "Pardon My French".
pub(super) const ABOUT_A_LANGUAGE: &[&str] = &[
    "the", "a", "an", "my", "your", "his", "her", "our", "their", "in", "of", "to", "from", "for",
    "and", "with", "speak", "speaking", "learning", "good", "going", "double", "half", "nail",
    "country", "easy", "dawn", "pad",
];

/// Each language as audio, and as subtitles ("Eng Subs", "Sub ITA", "SUBBED.ENG").
pub(super) static LANGUAGES: LazyLock<Vec<(Regex, Regex, &'static str)>> = LazyLock::new(|| {
    LANGUAGE_NAMES
        .iter()
        .map(|(names, code)| {
            let subtitle = format!(
                r"(?:{names})[\s._-]?(?:hc[\s._-])?(?:{SUBTITLED})|(?:{SUBTITLED}):?[\s._-]?(?:en[\s._-])?(?:{names})|(?:{names})subs?"
            );
            (token(&format!(r"(?:\dx)?(?:{names})")), token(&subtitle), *code)
        })
        .collect()
});

/// Brackets and what's in them.
pub(super) static BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").expect("a valid pattern"));

// Every pattern from here on is a literal, and the tests read names with each of them, so
// none of the `expect`s below can fire.
pub(super) static EXTENSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(mkv|mp4|m4v|avi|ts|m2ts|wmv|webm|nzb|torrent)$").expect("a valid pattern")
});
/// "[ www.Torrenting.com ] - ", "www.UIndex.org - ", "(example.com) " and "example.com - " in
/// front of a name.
pub(super) static SITE_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*(?:\[?\s*www\.[a-z0-9.\-]+\.[a-z]{2,}\s*\]?\s*-?|\(\s*[a-z0-9.\-]+\.(?:com|net|org)\s*\)|[a-z0-9.\-]+\.(?:com|net|org|org\.au|com\.au)\s+-\s)\s*",
    )
    .expect("a valid pattern")
});
pub(super) static PREFIX_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\[([^\]]{1,40})\]\s*").expect("a valid pattern"));
/// "S01E02", "S01 E02", "S01.E.02", "S01.Ep.02", "S01 - EP02". Not "S01 e 02", where "e" may be
/// "and".
pub(super) static SEASON_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])S(\d{1,4})(?:E[\s._-]?|\.(?-i:E)\.|[\s._-]{0,3}(?:Ep[\s._-]?|E))(\d{1,5})")
        .expect("a valid pattern")
});
/// "Season", in the languages releases are named in.
const SEASON_WORD: &str = "Season|Saison|Staffel|Stagione|Temporada|Sezon";
/// "Season 1 Episode 2", "Staffel 1 Folge 2", "Season 2 - Ep 4".
pub(super) static SEASON_EPISODE_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])(?:{SEASON_WORD})[\s._-]?(\d{{1,4}})[\s._,-]{{0,3}}(?:(?:Episode|Episodio|Folge|Ep|Cap[ií]tulo)[\s._-]?|E)(\d{{1,5}})"
    ))
    .expect("a valid pattern")
});
/// "1x02", and the first of "1x02x03".
pub(super) static CROSS_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(\d{1,2}|199\d|20[0-3]\d)x(\d{2,3})(?:[^a-z0-9]|x\d|$)")
        .expect("a valid pattern")
});
/// "Show - 2x4 - Title" and "Show - 2x9-2x10 - Title": one digit counts only between dashes.
pub(super) static CROSS_SHORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s-\s(\d{1,2})x(\d)(?:\s-\s|-\d{1,2}x\d|$)").expect("a valid pattern")
});
/// "[Cap.104]", and "[Cap.111_120]" for several: a season and two digits of episode.
pub(super) static CAP_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[Cap[\s.]*(\d{1,2})(\d\d)(?:_(\d{1,2})(\d\d))?\]").expect("a valid pattern")
});
/// "E05" or "Ep05" (two digits or more, so "E3" isn't one), or "Episode 5".
pub(super) static BARE_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(?:Ep?(\d{2,5})|Episode[\s._-]?(\d{1,5}))(?:[^a-z0-9]|$)")
        .expect("a valid pattern")
});
/// Another episode right after one: what stands between them, the season when it's named again,
/// how it's marked, and its number.
pub(super) static ONE_MORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?<between>\s?[-+]\s?|[\s._])?(?:(?:S(?<season>\d{1,4})[\s._]?)?(?<marked>Ep?)|(?<cross>\d{1,4})?(?<x>x))?(?<number>\d{1,5})",
    )
    .expect("a valid pattern")
});
/// Half an episode: ".5" right after its number, and nothing more ("S01E05.5.1" is sound).
pub(super) static HALF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\.5(?:\s|\[|\(|$)").expect("a valid pattern"));
/// "of 8" after "S01E01-08": how many episodes the season has.
pub(super) static OF_ALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*(?:of|из)\s*(\d{1,4})\b").expect("a valid pattern"));
pub(super) static DAILY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^0-9])((?:19|20)\d\d)[.\-\s](0[1-9]|1[0-2])[.\-\s](0[1-9]|[12]\d|3[01])(?:[^0-9]|$)").expect("a valid pattern")
});
/// " - 05", " - 05v2", " - 1085", and " - 05.5", a recap between episodes.
pub(super) static ABSOLUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s-\s(?<number>\d{1,4})(?<half>\.5)?(?:v(?<version>\d))?(?:\s|\[|\(|$)")
        .expect("a valid pattern")
});
/// "Show (2011) - 141 [": a year in brackets right before the number, and no word after it, as
/// "Show (1994) - 10 Seasons" has.
pub(super) static YEAR_THEN_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\((?:19|20)\d\d\)\s-\s\d{1,4}(?:\.5)?(?:v\d)?(?:\s*(?:\[|\(|$)|\s-\s)")
        .expect("a valid pattern")
});
/// "(01-12)", "[01~12]", "(001-220 + Movies)", " - 01 ~ 12", " - 01-12", and " 001-574 " with no
/// spaces around its dash. A bare "8 - 12" is not a batch.
pub(super) static BATCH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:[\[(](\d{1,4})\s*[-~]\s*(\d{1,4})(?:\s*\+[^\])]*)?[\])]|\s-\s(\d{1,4})\s*[-~]\s*(\d{1,4})(?:\s|\[|\(|$)|\s(\d{2,4})-(\d{2,4})(?:\s|\[|\(|$))").expect("a valid pattern")
});
/// "Show 01 - 119 [" and "Show 1-13 (": from the first episode, with no brackets around it.
pub(super) static FROM_FIRST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s(?:0{1,2}1\s?-\s?|1-)(?<last>\d{2,4})(?:\s|\[|\(|$)").expect("a valid pattern")
});
/// A fansub's number in brackets of its own: "Show [05][1080p]", "[12 END]", "[第05话]".
pub(super) static BRACKETED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[第?(?<number>\d{2,4})\s?(?:v(?<version>\d)|END|Fin|完|集|话|話)?\]")
        .expect("a valid pattern")
});
/// A file's checksum ("[E63F2984]"), which fansubs put on one episode's file, not on a pack.
pub(super) static CHECKSUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[0-9A-Fa-f]{8}\]").expect("a valid pattern"));
/// A fansub's number at the end of the title, with no dash: "Show 214", "Show 07 (1280x720)".
pub(super) static TRAILING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s(?<number>\d{2,4})(?:v(?<version>\d))?\s*(?:[\[(]|$)").expect("a valid pattern")
});
/// Words a number belongs to: "Season 02", "Vol. 1-13" and "Movie 02" are no episodes.
pub(super) static NUMBERS_ANOTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z])(?:{SEASON_WORD}|Seasons|S\d*|Vol(?:ume)?s?|Parts?|Pt|Cour|Movies?|Films?|No|OVA|OAD|SP|Specials?|NCOP|NCED|\d+)[\s._]*$"
    ))
    .expect("a valid pattern")
});
/// What a fansub's number counts when it isn't the show's episodes: "Show OVA [01]", "[NCOP][01]",
/// "Show ED 02".
pub(super) static NOT_AN_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[^A-Za-z])(?:OP|ED|SP|CM|PV|(?i:OVA|OAD|Specials?|NC\s?OP|NC\s?ED|Menus?|Openings?|Endings?|Trailers?|Previews?|Teasers?|Creditless|Movies?|Films?))\d*[\s._\[\]]*$",
    )
    .expect("a valid pattern")
});
/// A number from the first episode before the season and episode: "Show - 05" of
/// "Show - 05 - S01E05".
pub(super) static NUMBER_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*\S)\s+-\s+(\d{1,4})(?:\.5)?$").expect("a valid pattern"));
/// An edition before the year: "Movie EXTENDED CUT" of "Movie.EXTENDED.CUT.2013". "Uncut" isn't
/// one, as titles end in it.
pub(super) static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.*\S)\s+(?:(?:extended|unrated|theatrical|remastered|imax)(?:\s+(?:cut|edition|version))?|director'?s\s+cut)$")
        .expect("a valid pattern")
});
/// A season at the end of an anime title: "Season 2", "(Season 2)", "2nd Season", "S2".
pub(super) static TITLE_SEASON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s+\(?(?:Season\s*(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)\s+Season|S(\d{1,2}))\)?$")
        .expect("a valid pattern")
});
pub(super) static COMPLETE_SERIES: LazyLock<Regex> =
    LazyLock::new(|| token(r"(?:the[\s._-]+)?complete[\s._-]+(?:series|collection)"));
/// "S01-S05", "Season 1-3", "Seasons.1-3". `gap` is what's between the two when the second has
/// no "S" of its own.
pub(super) static SEASON_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])(?:(?<letter>S)|(?:{SEASON_WORD}|Seasons)[\s._-]?)(?<first>\d{{1,3}})(?:[\s._-]*-[\s._-]*(?:S|(?:{SEASON_WORD}|Seasons)[\s._-]?)|(?<gap>[\s._-]*-[\s._-]*))(?<last>\d{{1,3}})(?:[^a-z0-9]|$)"
    ))
    .expect("a valid pattern")
});
/// "S01.S02.S03".
pub(super) static SEASON_LIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(S\d{1,3}(?:[\s._-]+S\d{1,3})+)(?:[^a-z0-9]|$)")
        .expect("a valid pattern")
});
/// "S01+02", "S01+S02", "S1+S2+S3", "Season 1+2": a number after every plus, so "HDR10+" and
/// "DD+5.1" aren't seasons.
pub(super) static SEASON_PLUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])((?:S|Seasons?[\s._-]?)\d{1,3}(?:[\s._]*\+[\s._]*(?:S|Seasons?[\s._-]?)?\d{1,3})+)(?:[^a-z0-9]|$)").expect("a valid pattern")
});
/// "Season 1 and 2", "Stagione 1 e 2".
pub(super) static SEASON_AND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])((?:{SEASON_WORD}|Seasons|Stagioni|Temporadas|Staffeln|Saisons)[\s._-]?\d{{1,2}}[\s._]+(?:&|and|e|y|et|und)[\s._]+\d{{1,2}})(?:[^a-z0-9]|$)"
    ))
    .expect("a valid pattern")
});
/// A part of one season, right after it: "Season 3 Part 1", "Season 3 pt2.", "S03 Pt. 2", "S3
/// Pt2", "Season 3 Cour 2", "S02 Part Two", "S02 Part II". Parts joined to it ("Parts 1-2",
/// "Part 1+2", "Part 1 & 2") are in `last`. A spaced dash ("Part 2 - 05") isn't a join.
pub(super) static SEASON_PART: LazyLock<Regex> = LazyLock::new(|| {
    let number = r"\d{1,2}|one|two|three|four|iv|i{1,3}";
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])(?:S|(?:{SEASON_WORD})[\s._-]?)(\d{{1,3}})[\s._-]+(?:Parts?|Pt|Cour|(?<volume>Vol(?:ume)?))[\s._-]*({number})(?:(?:[\s._]*[+&~][\s._]*|-|[\s._]+and[\s._]+)(?:(?:Parts?|Pt|Cour|Vol(?:ume)?)[\s._-]*)?(?<last>{number})(?:[^a-z0-9]|$)|[^a-z0-9]|$)"
    ))
    .expect("a valid pattern")
});
/// "Part", "Cour" or "Vol" right after a season, whatever follows it ("Pt" may be Portuguese).
pub(super) static PART_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:parts?|cour|vol(?:ume)?)(?:[^a-z]|$)").expect("a valid pattern")
});
/// A season's extras or subtitles alone ("S05 EXTRAS", "S02.SUBPACK"), not its episodes. With a
/// plus ("S01 + Extras") they come beside the season.
pub(super) static NOT_THE_SEASON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s._-]*[\[(]?(?:extras?|bonus|featurettes?|sub[\s._-]?packs?|subs[\s._-]?only)(?:[^a-z]|$)")
        .expect("a valid pattern")
});
/// A number standing right after a season ("S21 999", "S06.01.1999", "S2 - 05"): one of its
/// episodes, or counted from the first; which one the name doesn't say. `unit` when it counts
/// something else ("S01 10 bit", "S01 12 Episodes").
pub(super) static NUMBER_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\s._]*(?:-[\s._]*)?(\d{2,4})(?:[\s._]+(?<unit>(?i)bits?|fps|hz|ep(?:isode)?s)\b|[\s._\[(-]|$)").expect("a valid pattern")
});
/// Audio channels right after a number: "PT.5.1" is Portuguese and 5.1 sound, not part 5.
pub(super) static CHANNELS_AFTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\s.][01](?:[^0-9]|$)").expect("a valid pattern"));
pub(super) static SEASON_ONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])(?:(?<letter>S)(?<season>\d{{1,3}}|199\d|20[0-3]\d)|(?:{SEASON_WORD})[\s._-]?(?<worded>\d{{1,3}}))(?:[^a-z0-9]|$)"
    ))
    .expect("a valid pattern")
});
pub(super) static PROPER_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:proper|repack|rerip)(\d)?$").expect("a valid pattern"));
pub(super) static CHANNELS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^0-9])([1-9])[\s.]([01])(?:$|[^0-9])").expect("a valid pattern")
});
pub(super) static CHANNEL_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^0-9a-z])([268])ch(?:$|[^a-z])").expect("a valid pattern")
});
pub(super) static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\d|[\s._\-\[(])v([2-9])(?:$|[^0-9a-z])").expect("a valid pattern")
});

/// Words that end a name after a dash but aren't a group.
pub(super) const NOT_GROUPS: &[&str] = &[
    "dl", "rip", "hd", "ma", "x264", "x265", "h264", "h265", "hevc", "avc", "web", "audio", "subs",
    "sub", "dub", "remux", "hdr", "dv", "atmos", "uhd", "bluray", "1080p", "2160p", "720p",
];
/// What reposters add after the real group.
pub(super) static REPOSTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)-(?:obfuscat(?:ed|ion)|xpost|scrambled|postbot|rakuv[a-z0-9]*|sample|asrequested|alternativetorequested|buymore|chamele0n|gerov|z0ids3n|whiterev|altezachen|4p|4planet|nzbgeek|rp|repackpost|pre|\d)$",
    )
    .expect("a valid pattern")
});
/// Groups whose name has a dash in it.
pub(super) static DASHED_GROUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[-.\s])(D-Z0N3|Erai-raws|Fight-BB|Blu-bits|DX-TV|FTW-HS|VH-PROD)$")
        .expect("a valid pattern")
});
/// Collectives that sign after their encoder: "(… Tigole) [QxR]".
pub(super) static COLLECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s.\[(](QxR|TAoE|UTR|SEV|HDO)[\])]*$").expect("a valid pattern")
});
/// "[Softsubs (Group)]", which names the group of a name that starts with its title.
pub(super) static SOFTSUBS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[softsubs \(([^()]+)\)\]").expect("a valid pattern"));
/// A last word that says something else than who made the release.
pub(super) static NO_ENCODER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:[\d.]+|.*\d(?:bits?|p|i|fps|[gm]i?b|ch)|bits?|x26[45]|h26[45]|hevc|avc|av1|vc-?1|xvid|sdr|hdr.*|dv|dovi|hlg|remux|hybrid|aac.*|e?ac-?3|ddp?.*|dts.*|flac|opus|truehd|atmos|l?pcm|ma|multi|dual|audio|e?-?subs?|multi-?subs?|web.*|blu-?ray|bd.*|hdtv|dvd.*|uhd|raw|batch|complete|proper|repack\d?|v\d|mkv|mp4|avi|dub(?:bed)?|uncensored|uncut|extended|remastered|imax|amzn|nf|dsnp|hmax|atvp|pcok|hulu|itunes|cr|[gm]i?b|subtitle[sd]?|softsubs?|hardsubs?)$",
    )
    .expect("a valid pattern")
});
/// A digit that isn't one of 0 to 9.
pub(super) static OTHER_DIGIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{Nd}--0-9]$").expect("a valid pattern"));
