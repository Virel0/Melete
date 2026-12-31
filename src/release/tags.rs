//! What a release's tags say: resolution, source, codecs, audio channels, languages, version
//! and propers.

use super::*;

/// The resolution the tags name.
pub(super) fn resolution(has: &impl Fn(&Regex) -> bool) -> Option<i64> {
    [
        (&*R2160, 2160),
        (&*R1080, 1080),
        (&*R720, 720),
        (&*R576, 576),
        (&*R480, 480),
        (&*FHD, 1080),
        (&*R4K, 2160),
    ]
    .into_iter()
    .find(|(r, _)| has(r))
    .map(|(_, res)| res)
}

/// Whether the tags name a remux, the source, and whether it's a full disc.
pub(super) fn source_and_disc(
    tags: &str,
    has: &impl Fn(&Regex) -> bool,
) -> (bool, Option<Source>, bool) {
    let dvd = has(&DVDRIP) || has(&DVD);
    let remux = has(&REMUX);
    // A remux is a disc's, unless the name says it's a stream's or a broadcast's.
    let of_a_disc = remux && !dvd && !has(&WEBDL) && !has(&WEBRIP) && !has(&HDTV);
    // From the most to the least specific: "WEBRip" before "WEB", Blu-ray before DVD.
    let source = [
        (has(&CAMRIP) || has(&CAM), Source::Cam),
        (has(&TELESYNCS) || has(&TELESYNC), Source::Telesync),
        (has(&TELECINES) || has(&TELECINE), Source::Telecine),
        (has(&SCREENERS) || has(&SCREENER), Source::Screener),
        (has(&BLURAY) || of_a_disc, Source::Bluray),
        (has(&WEBRIP), Source::WebRip),
        (has(&WEBDL), Source::WebDl),
        // Last, since "-BD" is a group too.
        (has(&BD), Source::Bluray),
        (has(&HDRIP), Source::WebRip),
        (has(&WEB), Source::WebDl),
        (has(&HDTV), Source::Hdtv),
        (dvd, Source::Dvd),
    ]
    .into_iter()
    .find(|(found, _)| *found)
    .map(|(_, source)| source);
    let rip = tags.to_ascii_lowercase().contains("rip");
    let encoded = has(&H264) && !has(&DISC_CODEC) || has(&H265) || rip;
    let disc = match source {
        Some(Source::Bluray) => {
            !remux
                && ((has(&COMPLETE) && !has(&ENCODER))
                    || has(&ISO)
                    || (has(&UNTOUCHED) && !has(&ENCODER) && !rip)
                    || has(&DISC_SIZE)
                    || (has(&DISC_CODEC) && !encoded))
        }
        Some(Source::Dvd) => has(&DVD_DISC),
        _ => false,
    };
    (remux, source, disc)
}

/// The video codec the tags name.
pub(super) fn video_codec(has: &impl Fn(&Regex) -> bool) -> Option<&'static str> {
    [
        (&*H265, "h265"),
        (&*H264, "h264"),
        (&*AV1, "av1"),
        (&*XVID, "xvid"),
        (&*MPEG2, "mpeg2"),
    ]
    .into_iter()
    .find(|(r, _)| has(r))
    .map(|(_, codec)| codec)
}

/// The audio codec the tags name.
pub(super) fn audio_codec(has: &impl Fn(&Regex) -> bool) -> Option<&'static str> {
    [
        (&*TRUEHD, "truehd"),
        (&*DTS_X, "dts-x"),
        (&*DTS_HRA, "dts-hd hra"),
        (&*DTS_HD, "dts-hd ma"),
        (&*DTS, "dts"),
        (&*EAC3, "eac3"),
        (&*AC3, "ac3"),
        (&*FLAC, "flac"),
        (&*OPUS, "opus"),
        (&*PCM, "pcm"),
        (&*AAC, "aac"),
        (&*MP3, "mp3"),
    ]
    .into_iter()
    .find(|(r, _)| has(r))
    .map(|(_, codec)| codec)
}

/// The audio channels the tags name ("5.1"), from a layout or a channel count.
pub(super) fn audio_channels(tags: &str) -> Option<String> {
    CHANNELS
        .captures(tags)
        .map(|c| format!("{}.{}", &c[1], &c[2]))
        .or_else(|| {
            CHANNEL_COUNT.captures(tags).map(|c| match &c[1] {
                "8" => "7.1".to_owned(),
                "6" => "5.1".to_owned(),
                _ => "2.0".to_owned(),
            })
        })
}

/// The audio languages, the subtitle languages, and the tags left once both are taken out.
pub(super) fn languages(
    tags: &str,
    multi_subs: bool,
    has: &impl Fn(&Regex) -> bool,
) -> (Vec<&'static str>, Vec<&'static str>, String) {
    let mut subtitles: Vec<&'static str> = Vec::new();
    let mut audio_tags = tags.to_owned();
    // "[Subs: English, French]" lists nothing heard.
    for list in SUBTITLE_BRACKET.find_iter(tags) {
        for (audio, _, code) in LANGUAGES.iter() {
            if audio.is_match(list.as_str()) && !subtitles.contains(code) {
                subtitles.push(code);
            }
        }
        audio_tags = audio_tags.replace(list.as_str(), " ");
    }
    for (_, subtitle, code) in LANGUAGES.iter() {
        if subtitle.is_match(&audio_tags) {
            if !subtitles.contains(code) {
                subtitles.push(code);
            }
            audio_tags = subtitle.replace_all(&audio_tags, " ").into_owned();
        }
    }
    if has(&VOSTFR) && !subtitles.contains(&"fr") {
        subtitles.push("fr");
    }
    for r in [&*VOSTFR, &*MULTI_SUBS] {
        audio_tags = r.replace_all(&audio_tags, " ").into_owned();
    }
    // "(1080p ENG-ITA) Multisub" says what's heard among the tags in brackets before the word;
    // "[1080p][ENG][SPA][Multi-Subs]" lists the subtitles.
    let heard = MULTI_SUBS
        .find(tags)
        .map(|m| tags[..m.start()].trim_end())
        .filter(|before| before.ends_with([')', ']']))
        .filter(|before| {
            let last = before.rfind(['(', '[']).unwrap_or(0);
            first_strong(&before[last..], 0).is_some()
        });
    let mut languages = Vec::new();
    for (audio, _, code) in LANGUAGES.iter() {
        if audio.is_match(&audio_tags) {
            audio_tags = audio.replace_all(&audio_tags, " ").into_owned();
            if multi_subs && !heard.is_some_and(|before| audio.is_match(before)) {
                if !subtitles.contains(code) {
                    subtitles.push(code);
                }
            } else {
                languages.push(*code);
            }
        }
    }
    // "Dubbed" alone is into English; after another language it's into that one.
    let codes = codes(if multi_subs {
        heard.unwrap_or_default()
    } else {
        &audio_tags
    });
    if has(&ENGLISH_DUB) || (DUB.is_match(&audio_tags) && languages.is_empty() && codes.is_empty())
    {
        languages.push("en");
    }
    languages.extend(codes);
    let mut seen = Vec::new();
    languages.retain(|code| {
        !seen.contains(code) && {
            seen.push(*code);
            true
        }
    });
    (languages, subtitles, audio_tags)
}

/// The languages named by a code in capitals ("PL", "EN+ES"), but for those of subtitles.
fn codes(tags: &str) -> Vec<&'static str> {
    let tags = LAST_DASH.replace(tags, " ");
    let tags = DTS_ES.replace_all(&tags, " ");
    let tags = CODES_OF_SUBTITLES.replace_all(&tags, " ");
    tags.split(|c| is_separator(c) || c == '|')
        .filter_map(|word| LANGUAGE_CODES.iter().find(|(code, _)| *code == word))
        .map(|(_, language)| *language)
        .collect()
}

/// Whether a word is written like a scene tag: nearly all capitals ("FRENCH", "MULTi",
/// "iNTERNAL"), or starting with a digit ("4K", "10bit"). "The", "Cam" and "Dual" aren't, but
/// propers are, which scene names write in mixed case.
fn scene_case(word: &str) -> bool {
    let letters = word.chars().filter(char::is_ascii_alphabetic).count();
    let capitals = word.chars().filter(char::is_ascii_uppercase).count();
    word.starts_with(|c: char| c.is_ascii_digit())
        || (capitals >= 2 && capitals * 4 >= letters * 3)
        || PROPER_WORD.is_match(word)
        || XVID.is_match(word)
}

/// The words of `text` outside brackets.
fn plain_words(unbracketed: &str) -> Vec<&str> {
    unbracketed
        .split(is_separator)
        .filter(|word| !word.is_empty())
        .collect()
}

/// `words`, which are tags of `text`, with what counts in any case: words in brackets, since
/// fansubs tag "(English Dub)", and "German DL".
fn with_brackets(words: Vec<&str>, text: &str, unbracketed: &str) -> String {
    words
        .into_iter()
        .chain(BRACKETS.find_iter(text).map(|m| m.as_str()))
        .chain(DUAL_LANGUAGE.find_iter(unbracketed).map(|m| m.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words of `text` written like scene tags.
pub(super) fn tag_like_words(text: &str) -> String {
    let unbracketed = BRACKETS.replace_all(text, " ");
    let mut words = plain_words(&unbracketed);
    words.retain(|word| scene_case(word));
    with_brackets(words, text, &unbracketed)
}

/// The tags in `zone`, what's between a release's title or episode and its first strong tag:
/// words written like tags, and languages in any case where they count. That's anywhere after a
/// film's year or in a pack, and at the end of an episode's name unless it's about the language
/// ("The German").
pub(super) fn zone_tags(zone: &str, episodes: &Episodes) -> String {
    let unbracketed = BRACKETS.replace_all(zone, " ");
    let mut words = plain_words(&unbracketed);
    // "Cat" is an animal more often than Catalan.
    let name = |word: &str| LANGUAGE_NAME.is_match(word) && !matches!(word, "Cat" | "cat");
    let language = |word: &str| name(word) || LANGUAGE_WORD.is_match(word);
    // "Web" keeps "Web DL" from being "German DL".
    let counts = |word: &str| {
        language(word) || is_code(word) || scene_case(word) || word.eq_ignore_ascii_case("web")
    };
    let named = matches!(
        episodes,
        Episodes::Standard { .. } | Episodes::Absolute(_) | Episodes::Daily(_)
    );
    if !named {
        words.retain(|word| counts(word));
        return with_brackets(words, zone, &unbracketed);
    }
    let last = words
        .iter()
        // "Spanish 101" is a lesson.
        .rposition(|word| {
            *word == "101" || !(language(word) || NO_ENCODER.is_match(word) || is_code(word))
        })
        .map_or(0, |at| at + 1);
    let (before, tags) = words.split_at(last);
    let read = before.last().is_none_or(|before| {
        let about = ABOUT_A_LANGUAGE.contains(&before.to_ascii_lowercase().as_str());
        // A short one ends a name too often ("Mob Rus"), and "Rub a Dub" names none.
        let short = tags.iter().any(|word| name(word) && word.len() <= 3);
        let some = tags
            .iter()
            .any(|word| language(word) && word.len() > 3 || is_code(word));
        !about && !short && some
    });
    // In a name, "DE" and "EN" are words.
    let in_name = |word: &str| scene_case(word) && !is_code(word);
    let words = before.iter().copied().filter(|word| in_name(word)).chain(
        tags.iter()
            .copied()
            .filter(|word| if read { counts(word) } else { in_name(word) }),
    );
    with_brackets(words.collect(), zone, &unbracketed)
}

/// Whether a word is a language's code.
fn is_code(word: &str) -> bool {
    LANGUAGE_CODES.iter().any(|(code, _)| *code == word)
}

/// The anime re-release version: "v2" in the tags, or after an episode number.
pub(super) fn version(tags: &str, episodes: &Episodes, rest: &str) -> Option<u8> {
    VERSION
        .captures(tags)
        .and_then(|c| c[1].parse().ok())
        .or(match episodes {
            Episodes::Absolute(_) | Episodes::Standard { .. } => ABSOLUTE
                .captures(rest)
                .and_then(|c| c.name("version")?.as_str().parse().ok()),
            _ => None,
        })
}

/// PROPER, REPACK and RERIP, with REPACK2 counting two.
pub(super) fn propers(tags: &str) -> u8 {
    counted(tags, |_| true)
}

/// REPACK and RERIP alone, counted the same way.
pub(super) fn repacks(tags: &str) -> u8 {
    counted(tags, |word| {
        !word.to_ascii_lowercase().starts_with("proper")
    })
}

fn counted(tags: &str, counts: impl Fn(&str) -> bool) -> u8 {
    let total: u32 = tags
        .split(is_separator)
        .filter(|w| counts(w))
        .filter_map(|w| PROPER_WORD.captures(w))
        .map(|c| c.get(1).and_then(|n| n.as_str().parse().ok()).unwrap_or(1))
        .sum();
    total.min(u8::MAX as u32) as u8
}
