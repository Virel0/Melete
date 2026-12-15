use super::*;

/// A styled script with a spoken line at each of `lines` (start, end), and two signs.
pub(crate) fn script(lines: &[(f64, f64)]) -> String {
    let mut text = String::from(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 1920\nPlayResY: 1080\n\n\
         [V4+ Styles]\nFormat: Name, Fontname, Fontsize, Alignment\n\
         Style: Default,Some Sans,60,2\nStyle: Sign,Some Serif,40,8\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 0,0:00:01.00,0:00:04.00,Sign,,0,0,0,,{\\pos(960,100)}A sign\n",
    );
    for (n, (start, end)) in lines.iter().enumerate() {
        text.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,Line {n}, with a comma\\Nand a second row\n",
            format_time(*start),
            format_time(*end)
        ));
    }
    text.push_str("Comment: 0,0:00:02.00,0:00:03.00,Default,,0,0,0,,a note\n");
    text.push_str(
        "Dialogue: 1,0:20:00.00,0:20:03.00,Sign,,0,0,0,,{\\an8\\fad(200,200)}Next time\n",
    );
    text
}

/// `n` lines every 4 seconds from `from`, each 2.5 seconds long.
pub(crate) fn every_four(from: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let at = from + 4.0 * i as f64;
            (at, at + 2.5)
        })
        .collect()
}

#[test]
fn reads_a_styled_script_and_its_spoken_lines() {
    let lines = every_four(10.0, 25);
    let read = read(script(&lines).as_bytes()).unwrap();
    assert_eq!(read.spoken(), lines);
    // The signs and the comment are events, not spoken.
    assert_eq!(read.events.len(), 28);
    let with_bom = format!("\u{feff}{}", script(&lines));
    assert!(read_ok(with_bom.as_bytes()));
}

fn read_ok(bytes: &[u8]) -> bool {
    read(bytes).is_ok()
}

#[test]
fn refuses_what_isnt_a_styled_script_with_enough_dialogue() {
    let lines = every_four(10.0, 25);
    let good = script(&lines);
    let why = |bytes: &[u8]| read(bytes).unwrap_err();
    assert!(why(b"\xff\xfe\x00not utf8").contains("UTF-8"));
    assert!(why(b"1\n00:00:01,000 --> 00:00:02,000\nAn SRT\n").contains("not an ASS script"));
    assert!(why(good.replace("[Script Info]", "[Other]").as_bytes()).contains("Script Info"));
    assert!(
        why(good
            .replace("Style: Default", "Nope: Default")
            .replace("Style: Sign", "Nope: Sign")
            .as_bytes())
        .contains("no styles")
    );
    assert!(why(good.replace("0:00:14.00", "0:00:1x.00").as_bytes()).contains("times"));
    assert!(
        why(good
            .replace("\nFormat: Layer", "\nFormat: Layer, Text, Start")
            .as_bytes())
        .contains("Format")
    );
    assert!(why(script(&every_four(10.0, 5)).as_bytes()).contains("too few"));
    let plain = good
        .replace("{\\pos(960,100)}", "")
        .replace("{\\an8\\fad(200,200)}", "")
        .replace(",Sign,", ",Default,");
    assert!(why(plain.as_bytes()).contains("aren't styled"));
    let nul = good.replace("a note", "a\0note");
    assert!(why(nul.as_bytes()).contains("aren't text"));
    let huge = format!("{good}{}", ";".repeat(MAX_SCRIPT));
    assert!(why(huge.as_bytes()).contains("larger"));
}

#[test]
fn moves_every_event_keeping_the_rest_as_it_was() {
    let lines = every_four(10.0, 25);
    let read = read(script(&lines).as_bytes()).unwrap();
    let moved = read.shifted(|t| if t < 50.0 { -3.0 } else { 20.5 });
    let again = super::read(moved.as_bytes()).unwrap();
    let expected: Vec<(f64, f64)> = lines
        .iter()
        .map(|&(s, e)| {
            if s < 50.0 {
                (s - 3.0, e - 3.0)
            } else {
                (s + 20.5, e + 20.5)
            }
        })
        .collect();
    assert_eq!(again.spoken(), expected);
    // The first sign (1 s to 4 s) moved before the start: it starts at 0 and keeps its end.
    assert!(
        moved.contains("Dialogue: 0,0:00:00.00,0:00:01.00,Sign,,0,0,0,,{\\pos(960,100)}A sign"),
        "{moved}"
    );
    assert!(
        moved.contains(
            "Dialogue: 1,0:20:20.50,0:20:23.50,Sign,,0,0,0,,{\\an8\\fad(200,200)}Next time"
        )
    );
    assert!(moved.contains("Line 3, with a comma\\Nand a second row"));
    assert!(moved.starts_with("[Script Info]\nScriptType: v4.00+\n"));
}

#[test]
fn an_event_moved_to_end_before_the_start_is_left_out() {
    let lines = every_four(10.0, 25);
    let read = read(script(&lines).as_bytes()).unwrap();
    let moved = read.shifted(|_| -9.0);
    assert!(!moved.contains("A sign"));
    assert!(moved.contains("Line 0,"));
}

#[test]
fn reads_and_writes_ass_times() {
    assert_eq!(parse_time("0:01:02.50"), Some(62.5));
    assert_eq!(parse_time("1:00:00.125"), Some(3600.125));
    assert_eq!(parse_time("0:61:00.00"), None);
    assert_eq!(parse_time("0:00:0a.00"), None);
    assert_eq!(parse_time("11:00:00.00"), None);
    assert_eq!(format_time(62.5), "0:01:02.50");
    assert_eq!(format_time(3723.456), "1:02:03.46");
    assert_eq!(format_time(-3.0), "0:00:00.00");
}

#[test]
fn tells_fonts_by_their_first_bytes() {
    assert_eq!(font_type(b"\x00\x01\x00\x00rest"), Some("font/ttf"));
    assert_eq!(font_type(b"OTTOrest"), Some("font/otf"));
    assert_eq!(font_type(b"ttcfrest"), Some("font/collection"));
    assert_eq!(font_type(b"wOFFrest"), Some("font/woff"));
    assert_eq!(font_type(b"wOF2rest"), Some("font/woff2"));
    assert_eq!(font_type(b"<html>"), None);
    assert_eq!(font_type(b"MZ\x90\x00"), None);
    assert_eq!(font_type(b"OT"), None);
}

#[test]
fn fonts_and_pictures_packed_into_the_script_are_left_out() {
    let lines = every_four(10.0, 25);
    let packed = script(&lines).replace(
        "[Events]",
        "[Fonts]\nfontname: Inner_0.ttf\n!!!!(-:8OP0``\n[[[[!!!!\n\n\
         [Graphics]\nfilename: logo.png\n(-:8OP0``!!!!\n\n[Events]",
    );
    let read = read(packed.as_bytes()).unwrap();
    let moved = read.shifted(|_| 1.0);
    for gone in [
        "[Fonts]",
        "Inner_0.ttf",
        "!!!!(-:8OP0``",
        "[[[[",
        "[Graphics]",
        "logo.png",
    ] {
        assert!(!moved.contains(gone), "{gone}: {moved}");
    }
    assert!(moved.contains("[V4+ Styles]") && moved.contains("[Events]"));
    assert_eq!(super::read(moved.as_bytes()).unwrap().spoken().len(), 25);
}

#[test]
fn drawings_too_large_to_show_are_refused() {
    let lines = every_four(10.0, 25);
    let good = script(&lines);
    let small = good.replace("}A sign", "\\p1}m 0 0 l 100 0 100 100 0 100{\\p0}A sign");
    assert!(read_ok(small.as_bytes()));
    // One shape of more than 64 KB.
    let shape = "l 10 10 ".repeat(9000);
    let huge = good.replace("}A sign", &format!("\\p1}}m 0 0 {shape}"));
    assert!(read(huge.as_bytes()).unwrap_err().contains("drawings"));
    // Shapes under the limit each, but most of the script.
    let shape = "l 10 10 ".repeat(5000);
    let many: String = (0..30)
        .map(|i| {
            format!(
                "Dialogue: 0,0:01:{i:02}.00,0:01:{i:02}.50,Sign,,0,0,0,,{{\\p1}}m 0 0 {shape}\n"
            )
        })
        .collect();
    let most = format!("{good}{many}");
    assert!(read(most.as_bytes()).unwrap_err().contains("drawings"));
}
