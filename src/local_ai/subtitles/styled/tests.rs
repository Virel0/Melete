use std::collections::BTreeMap;

use super::*;

/// A WebVTT file with these cues: (start, end, text).
fn vtt(cues: &[(&str, &str, &str)]) -> String {
    let mut out =
        String::from("WEBVTT\n\nNOTE Made by speech to text (a model) on this server\n\n");
    for (start, end, text) in cues {
        out.push_str(&format!("{start} --> {end}\n{text}\n\n"));
    }
    out
}

/// The script's `[Script Info]` values, by name.
fn info(script: &str) -> BTreeMap<String, String> {
    section(script, "[Script Info]")
        .filter(|row| !row.starts_with(';'))
        .filter_map(|row| row.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// The rows of one of the script's sections.
fn section<'a>(script: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    script
        .split("\n\n")
        .find(|s| s.starts_with(name))
        .unwrap_or_else(|| panic!("no {name} in {script}"))
        .lines()
        .skip(1)
}

/// The one style, its values by the names its Format row gives them.
fn style(script: &str) -> BTreeMap<String, String> {
    let rows: Vec<&str> = section(script, "[V4+ Styles]").collect();
    assert_eq!(rows.len(), 2, "a format and one style: {rows:?}");
    let names = rows[0].strip_prefix("Format: ").unwrap().split(", ");
    let values = rows[1].strip_prefix("Style: ").unwrap().split(',');
    let style: BTreeMap<String, String> = names
        .zip(values)
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    assert_eq!(style.len(), 23, "{style:?}");
    style
}

/// Each dialogue line: start and end in milliseconds, and its text, by the Format row's names.
fn dialogue(script: &str) -> Vec<(u64, u64, String)> {
    let rows: Vec<&str> = section(script, "[Events]").collect();
    assert_eq!(
        rows[0],
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    );
    rows[1..]
        .iter()
        .map(|row| {
            let fields: Vec<&str> = row
                .strip_prefix("Dialogue: ")
                .unwrap()
                .splitn(10, ',')
                .collect();
            assert_eq!(fields[3], "Default");
            (
                ass_time(fields[1]),
                ass_time(fields[2]),
                fields[9].to_owned(),
            )
        })
        .collect()
}

/// An ASS time (`H:MM:SS.CC`) in milliseconds, as libass reads one.
fn ass_time(time: &str) -> u64 {
    let (clock, hundredths) = time.split_once('.').unwrap();
    assert_eq!(hundredths.len(), 2, "{time}");
    let parts: Vec<u64> = clock.split(':').map(|p| p.parse().unwrap()).collect();
    assert_eq!(parts.len(), 3, "{time}");
    ((parts[0] * 60 + parts[1]) * 60 + parts[2]) * 1000 + hundredths.parse::<u64>().unwrap() * 10
}

/// What a renderer shows for a dialogue line's text, as libass reads it: override blocks
/// (`{…}`) left out, `\N` a new line, `\h` a no-break space, `\{` and `\}` braces, any other
/// backslash itself; zero-width spaces show nothing.
fn shown(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '{'
            && let Some(end) = rest.find('}')
        {
            rest = &rest[end + 1..];
            continue;
        }
        let after = &rest[c.len_utf8()..];
        let line = lines.last_mut().unwrap();
        match (c, after.chars().next()) {
            ('\\', Some('N' | 'n')) => lines.push(String::new()),
            ('\\', Some('h')) => line.push('\u{a0}'),
            ('\\', Some(brace @ ('{' | '}'))) => line.push(brace),
            ('\u{200b}', _) => {
                rest = after;
                continue;
            }
            _ => {
                line.push(c);
                rest = after;
                continue;
            }
        }
        // A two-letter command.
        rest = &rest[2..];
    }
    lines
}

/// Override blocks in a dialogue line's text, in order.
fn blocks(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        if start > 0 && rest.as_bytes()[start - 1] == b'\\' {
            rest = &rest[start + 1..];
            continue;
        }
        let end = start + rest[start..].find('}').unwrap();
        found.push(&rest[start..=end]);
        rest = &rest[end + 1..];
    }
    found
}

#[test]
fn the_script_has_its_one_style_white_outlined_and_shadowed_at_the_bottom() {
    let script = styled(
        &vtt(&[("00:00:01.000", "00:00:02.000", "Hello there")]),
        "Machine-made",
        Some((1920, 1080)),
    )
    .unwrap();
    assert!(script.starts_with("[Script Info]\n"), "{script}");
    let info = info(&script);
    assert_eq!(info["Title"], "Machine-made");
    assert_eq!(info["ScriptType"], "v4.00+");
    assert_eq!(info["ScaledBorderAndShadow"], "yes");
    assert_eq!(info["WrapStyle"], "0");

    let style = style(&script);
    assert_eq!(style["Name"], "Default");
    assert_eq!(style["Fontname"], "Source Sans 3 Semibold");
    assert_eq!(style["Fontname"], font::FAMILY);
    assert_eq!(style["Fontsize"], "73");
    assert_eq!(style["PrimaryColour"], "&H00FFFFFF", "white letters");
    assert_eq!(style["OutlineColour"], "&H00101010", "a dark outline");
    assert_eq!(style["BackColour"], "&H80000000", "a half-clear shadow");
    assert_eq!(style["BorderStyle"], "1", "outline and shadow, no box");
    assert_eq!(style["Outline"], "3.6");
    assert_eq!(style["Shadow"], "1.6");
    assert_eq!(style["Alignment"], "2", "bottom centre");
    assert_eq!(
        (style["MarginL"].as_str(), style["MarginR"].as_str()),
        ("192", "192")
    );
    assert_eq!(style["MarginV"], "54");
    assert_eq!(
        (style["Bold"].as_str(), style["Italic"].as_str()),
        ("0", "0")
    );

    assert_eq!(dialogue(&script), [(1000, 2000, "Hello there".to_owned())]);
}

#[test]
fn the_script_is_laid_out_for_the_videos_own_size() {
    let one = vtt(&[("00:01.000", "00:02.000", "Hi")]);
    for (video, picture, size, margin) in [
        (Some((1280, 720)), ("1280", "720"), "49", "36"),
        (Some((3840, 2160)), ("3840", "2160"), "147", "108"),
        (Some((1440, 1080)), ("1440", "1080"), "73", "54"),
        (Some((720, 480)), ("720", "480"), "33", "24"),
        // Unknown, or nothing a picture could be: a usual HD picture.
        (None, ("1920", "1080"), "73", "54"),
        (Some((0, 0)), ("1920", "1080"), "73", "54"),
        (Some((1920, -1)), ("1920", "1080"), "73", "54"),
    ] {
        let script = styled(&one, "Machine-made", video).unwrap();
        let info = info(&script);
        assert_eq!(
            (info["PlayResX"].as_str(), info["PlayResY"].as_str()),
            picture,
            "{video:?}"
        );
        let style = style(&script);
        assert_eq!(style["Fontsize"], size, "{video:?}");
        assert_eq!(style["MarginV"], margin, "{video:?}");
        let sides: i64 = style["MarginL"].parse().unwrap();
        let width: i64 = info["PlayResX"].parse().unwrap();
        assert_eq!(sides, (width as f64 / 10.0).round() as i64, "{video:?}");
    }
}

#[test]
fn long_lines_are_rewrapped_into_two_lines_of_even_width() {
    let long = "I told you already that we can't go back there tonight, not after what happened";
    let script = styled(
        &vtt(&[("00:00:01.000", "00:00:05.000", long)]),
        "Machine-made",
        Some((1920, 1080)),
    )
    .unwrap();
    let (_, _, text) = &dialogue(&script)[0];
    let lines = shown(text);
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(lines.join(" "), long, "every word kept, in order");
    let look = Look::for_video(Some((1920, 1080)));
    let widths: Vec<f64> = lines
        .iter()
        .map(|l| font::width(l.chars(), look.size as f64).unwrap())
        .collect();
    // No other place to break it gives two lines closer in width.
    let words: Vec<&str> = long.split(' ').collect();
    let gap = (widths[0] - widths[1]).abs();
    for at in 1..words.len() {
        let (top, bottom) = (words[..at].join(" "), words[at..].join(" "));
        let other = font::width(top.chars(), look.size as f64).unwrap()
            - font::width(bottom.chars(), look.size as f64).unwrap();
        assert!(
            gap <= other.abs() + 1e-9,
            "{lines:?} beats {top:?} / {bottom:?}"
        );
    }
    assert!(
        gap < 0.1 * widths[0].max(widths[1]),
        "even: {lines:?} {widths:?}"
    );
    assert!(
        !text.contains("\\fscx"),
        "two lines fit, drawn full size: {text}"
    );
}

#[test]
fn a_cue_is_never_more_than_two_lines() {
    let many = "word ".repeat(60);
    let cues: [&str; 3] = [
        // Three short rows.
        "One thing.\nAnother thing.\nAnd a third.",
        // Two rows, one too long for a line.
        "Wait.\nThis row alone is far longer than any line of subtitles should be.",
        // Far too much for two lines: kept on two, drawn smaller.
        &many,
    ];
    for text in cues {
        let script = styled(
            &vtt(&[("00:00:01.000", "00:00:04.000", text)]),
            "Machine-made",
            None,
        )
        .unwrap();
        let (_, _, line) = &dialogue(&script)[0];
        let lines = shown(line);
        assert!(lines.len() <= 2, "{text:?} became {lines:?}");
        assert_eq!(
            lines.join(" "),
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            "{text:?}"
        );
    }
    let script = styled(
        &vtt(&[("00:00:01.000", "00:00:04.000", &many)]),
        "Machine-made",
        None,
    )
    .unwrap();
    let (_, _, line) = &dialogue(&script)[0];
    let scale: u32 = line
        .strip_prefix("{\\fscx")
        .and_then(|rest| rest.split('\\').next())
        .unwrap_or_else(|| panic!("drawn smaller: {line}"))
        .parse()
        .unwrap();
    assert!((50..100).contains(&scale), "{line}");
    assert!(
        line.starts_with(&format!("{{\\fscx{scale}\\fscy{scale}}}")),
        "{line}"
    );
}

#[test]
fn lines_that_fit_keep_their_breaks() {
    let script = styled(
        &vtt(&[
            ("00:00:01.000", "00:00:02.000", "- Are you coming?\n- Yes."),
            ("00:00:02.000", "00:00:03.000", "  Just   one  line  "),
        ]),
        "Machine-made",
        None,
    )
    .unwrap();
    let texts: Vec<String> = dialogue(&script).into_iter().map(|d| d.2).collect();
    assert_eq!(texts, ["- Are you coming?\\N- Yes.", "Just one line"]);
}

#[test]
fn timing_is_kept_as_it_was() {
    let cues = [
        ("00:00:00.000", "00:00:01.230", "First"),
        ("00:00:01.230", "00:00:04.500", "Second, right after"),
        ("01:02:03.450", "01:02:05.000", "An hour in"),
        ("12:34.560", "12:35.990", "Minutes only"),
        ("10:00:00.010", "10:00:00.020", "Ten hours in"),
    ];
    let script = styled(&vtt(&cues), "Machine-made", None).unwrap();
    let got: Vec<(u64, u64)> = dialogue(&script).iter().map(|d| (d.0, d.1)).collect();
    assert_eq!(
        got,
        [
            (0, 1230),
            (1230, 4500),
            (3_723_450, 3_725_000),
            (754_560, 755_990),
            (36_000_010, 36_000_020),
        ]
    );
    let rows: Vec<&str> = section(&script, "[Events]").skip(1).collect();
    assert!(
        rows[2].starts_with("Dialogue: 0,1:02:03.45,1:02:05.00,"),
        "{}",
        rows[2]
    );

    // ASS holds hundredths: a time between them goes to the nearest, and lines that met
    // still meet.
    let script = styled(
        &vtt(&[
            ("00:00:01.004", "00:00:02.005", "One"),
            ("00:00:02.005", "00:00:03.999", "Two"),
        ]),
        "Machine-made",
        None,
    )
    .unwrap();
    let got: Vec<(u64, u64)> = dialogue(&script).iter().map(|d| (d.0, d.1)).collect();
    assert_eq!(got, [(1000, 2010), (2010, 4000)]);
}

#[test]
fn braces_and_backslashes_in_the_text_show_as_written() {
    let said = r"{\an8}Not a tag, a \N not a break, \h, \{ and a back\slash}";
    let script = styled(
        &vtt(&[("00:00:01.000", "00:00:02.000", said)]),
        "Machine-made",
        None,
    )
    .unwrap();
    let (_, _, text) = &dialogue(&script)[0];
    assert!(blocks(text).is_empty(), "no override block: {text}");
    assert!(text.starts_with("\\{\\\u{200b}an8\\}"), "{text}");
    // Only the break it was put on is a command; the text's own `\N` and `\h` aren't.
    assert_eq!(text.matches("\\N").count(), 1, "{text}");
    assert!(
        text.contains("\\\u{200b}N") && !text.contains("\\h"),
        "{text}"
    );
    let lines = shown(text);
    assert_eq!(lines.len(), 2, "re-wrapped, being long: {lines:?}");
    assert_eq!(lines.join(" "), said);

    // Escaped at a line's end, before the break it's put on.
    let script = styled(
        &vtt(&[("00:00:01.000", "00:00:02.000", "ends in \\\nnext {")]),
        "Machine-made",
        None,
    )
    .unwrap();
    let (_, _, text) = &dialogue(&script)[0];
    assert_eq!(shown(text), ["ends in \\", "next {"]);
}

#[test]
fn italics_and_bold_are_kept_and_other_tags_and_entities_read() {
    let script = styled(
        &vtt(&[
            (
                "00:00:01.000",
                "00:00:02.000",
                "<i>Somewhere far away</i> he said",
            ),
            (
                "00:00:02.000",
                "00:00:03.000",
                "<i>Two rows\nin italics</i>",
            ),
            (
                "00:00:03.000",
                "00:00:04.000",
                "<v Narrator><b>Loud</b> &amp; <c.yellow>clear</c> &lt;3&nbsp;x &#9834; &unknown",
            ),
            (
                "00:00:04.000",
                "00:00:05.000",
                "<ruby>漢<rt>かん</rt></ruby>",
            ),
        ]),
        "Machine-made",
        None,
    );
    // A ruby's letters aren't the font's: no styled version at all.
    assert!(script.is_none());

    let script = styled(
        &vtt(&[
            (
                "00:00:01.000",
                "00:00:02.000",
                "<i>Somewhere far away</i> he said",
            ),
            (
                "00:00:02.000",
                "00:00:03.000",
                "<i>Two rows\nin italics</i>",
            ),
            (
                "00:00:03.000",
                "00:00:04.000",
                "<v Narrator><b>Loud</b> &amp; <c.yellow>clear</c> &lt;3&nbsp;x &#9834; &unknown",
            ),
        ]),
        "Machine-made",
        None,
    )
    .unwrap();
    let texts: Vec<String> = dialogue(&script).into_iter().map(|d| d.2).collect();
    assert_eq!(texts[0], "{\\i1}Somewhere far away{\\i0} he said");
    assert_eq!(texts[1], "{\\i1}Two rows\\Nin italics");
    assert_eq!(
        texts[2],
        "{\\b1}Loud{\\b0} & clear <3\\hx \u{266a} &unknown"
    );
}

#[test]
fn text_the_font_has_no_letters_for_gets_no_styled_version() {
    for (text, styled_too) in [
        ("Ça va, Zoë? Ðobro. Привет! Γειά σου. Tiếng Việt", true),
        ("\u{266a} la la la \u{266a}", true),
        ("こんにちは", false),
        ("你好", false),
        ("안녕하세요", false),
        ("Hello \u{1f600}", false),
    ] {
        let made = styled(
            &vtt(&[
                ("00:00:01.000", "00:00:02.000", "Hello"),
                ("00:00:02.000", "00:00:03.000", text),
            ]),
            "Machine-made",
            None,
        );
        assert_eq!(made.is_some(), styled_too, "{text}");
    }
}

#[test]
fn what_speech_to_text_keeps_comes_back_word_for_word() {
    use crate::local_ai::subtitles::{Cue, webvtt};
    let cues: Vec<Cue> = [
        (0.5, 1.5, "Fish & chips <for two>"),
        (1.5, 2.25, "Tom's {big} day \\ again"),
    ]
    .into_iter()
    .filter_map(|(start, end, text)| Cue::new(start, end, text))
    .collect();
    let script = styled(&webvtt(&cues, "speech-to-text-1"), "Machine-made", None).unwrap();
    let got: Vec<(u64, u64, Vec<String>)> = dialogue(&script)
        .into_iter()
        .map(|(start, end, text)| (start, end, shown(&text)))
        .collect();
    assert_eq!(
        got,
        [
            (500, 1500, vec!["Fish & chips <for two>".to_owned()]),
            (1500, 2250, vec!["Tom's {big} day \\ again".to_owned()]),
        ]
    );
}

#[test]
fn headers_notes_and_broken_cues_are_left_out() {
    let vtt = "WEBVTT - with a title\r\n\r\nNOTE a note\r\nover two rows\r\n\r\nSTYLE\r\n::cue { color: red }\r\n\r\n\
               cue-1\r\n00:00:01.000 --> 00:00:02.000 align:start position:10%\r\nNamed\r\n\r\n\r\n\
               00:00:03.000 --> 00:00:04.000\r\n\r\n\
               00:00:05 --> 00:00:06.000\r\nNo millis\r\n\r\n\
               00:00:07.000 --> 00:00:08.000\r\n<i></i>\r\n";
    let script = styled(vtt, "Machine-translated", None).unwrap();
    assert_eq!(info(&script)["Title"], "Machine-translated");
    assert_eq!(dialogue(&script), [(1000, 2000, "Named".to_owned())]);
}

#[test]
fn the_font_is_the_release_unchanged_with_its_licence() {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(font::FONT)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        digest, "a3f4f8dcf343a8f24dc61951de93f3ba1558b15cd250ba24af8a40e957081b7d",
        "SourceSans3-Semibold.ttf from source-sans 3.052R"
    );
    assert!(font::LICENCE.contains("SIL Open Font License, Version 1.1"));
    assert!(font::LICENCE.contains("Reserved Font Name 'Source'"));
    // The family name a style names it by is the one the font gives itself.
    let family: Vec<u8> = font::FAMILY
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    assert!(font::FONT.windows(family.len()).any(|w| w == family));
    // Its tables read: letters it has, and widths that add up.
    assert!(font::has('a') && font::has('\u{266a}') && !font::has('あ'));
    let one = font::width("a".chars(), 1000.0).unwrap();
    let three = font::width("aaa".chars(), 1000.0).unwrap();
    assert!(one > 300.0 && one < 600.0, "{one}");
    assert!((three - 3.0 * one).abs() < 1e-9);
    assert_eq!(font::width("aあ".chars(), 1000.0), None);
}
