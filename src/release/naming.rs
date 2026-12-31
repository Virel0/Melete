//! A release's group, from the end of its name, and its title cleaned of separators.

use super::*;

/// The group a name ends with: "-GROUP", ignoring a trailing "[site]" tag, what reposters add
/// and a language, or the encoder that signs inside the brackets of its tags ("(1080p … Tigole)").
pub(super) fn suffix_group(rest: &str) -> Option<String> {
    let whole = rest.trim_end().trim_end_matches('-');
    if let Some(caps) = SOFTSUBS
        .captures(whole)
        .or_else(|| COLLECTIVE.captures(whole))
    {
        return Some(caps[1].to_owned());
    }
    let mut trimmed = whole;
    // "-[YTS.MX]" is the group; "[TGx]" and "(eztv)" after it are the site.
    if let Some(i) = trimmed.rfind(['[', '('])
        && trimmed.ends_with([']', ')'])
    {
        let site = trimmed[..i].trim_end_matches('-').ends_with(']');
        if trimmed[..i].ends_with('-') && !site {
            let group = &trimmed[i + 1..trimmed.len() - 1];
            return (!group.is_empty() && group.len() <= 32).then(|| group.to_owned());
        }
        if let Some(encoder) = encoder(&trimmed[i + 1..trimmed.len() - 1]) {
            return Some(encoder);
        }
        trimmed = trimmed[..i].trim_end();
        if site {
            trimmed = trimmed.trim_end_matches('-');
            trimmed = trimmed
                .rfind('[')
                .map_or(trimmed, |i| trimmed[..i].trim_end());
        }
    }
    dashed_group(trimmed)
}

/// The group after the last dash.
fn dashed_group(name: &str) -> Option<String> {
    let mut trimmed = name;
    while let Some(found) = REPOSTER.find(trimmed) {
        trimmed = &trimmed[..found.start()];
    }
    if let Some((before, last)) = trimmed.rsplit_once([' ', '_', '.'])
        && last.len() > 3
        && LANGUAGE_NAME.is_match(last)
        && before
            .rsplit_once('-')
            .is_some_and(|(_, group)| is_group(group))
    {
        trimmed = before;
    }
    if let Some(caps) = DASHED_GROUP.captures(trimmed) {
        return Some(caps[1].to_owned());
    }
    let (before, group) = trimmed.rsplit_once('-')?;
    // "DTS-X" and "DTS-ES" are sound formats.
    let sound = before.to_ascii_lowercase().ends_with("dts")
        && matches!(first_part(group).as_str(), "x" | "es");
    let group = group.strip_prefix(' ').unwrap_or(group);
    let spaced = trimmed.len() - group.len() > before.len() + 1;
    // "x265 - GROUP" is a group only among the tags; elsewhere it's an episode's name.
    if sound || (spaced && first_strong(before, 0).is_none()) {
        return None;
    }
    let known = NO_ENCODER.is_match(group) || LANGUAGE_NAME.is_match(group);
    (is_group(group) && !(spaced && known)).then(|| group.to_owned())
}

/// Whether a word after a dash can be a group.
fn is_group(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 32
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !NOT_GROUPS.contains(&first_part(word).as_str())
}

/// A word up to its first dot, in lower case.
fn first_part(word: &str) -> String {
    word.split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Who signs last inside the brackets of a name's tags: "1080p BluRay x265 10bit Tigole",
/// "… English - HONE".
fn encoder(tags: &str) -> Option<String> {
    first_strong(tags, 0)?;
    let (before, last) = tags.trim_end().rsplit_once([' ', '-'])?;
    let known = NO_ENCODER.is_match(last) || LANGUAGE_NAME.is_match(last);
    (!before.is_empty() && is_group(last) && !known).then(|| last.to_owned())
}

pub(super) fn clean_title(raw: &str) -> String {
    let spaced = if raw.trim().contains(' ') {
        raw.replace('_', " ")
    } else {
        raw.replace(['.', '_'], " ")
    };
    spaced
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == '(' || c == '[' || c.is_whitespace())
        .to_owned()
}

/// A name in the plain forms the patterns read: full-width digits ("１５８") and brackets
/// ("【05】") as the usual ones. A digit of another script is no number here.
pub(super) fn plain_forms(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '【' => '[',
            '】' => ']',
            '０'..='９' => char::from(b'0' + (u32::from(c) - u32::from('０')) as u8),
            _ if OTHER_DIGIT.is_match(c.encode_utf8(&mut [0; 4])) => '\u{b7}',
            _ => c,
        })
        .collect()
}

/// A fansub name's title: of several in brackets of their own ("[动画][Show][05]") the last one
/// in Latin letters, and without the number from the first episode before a season and episode
/// ("Show - 05 - S01E05").
pub(super) fn fansub_title(title: String, episodes: &Episodes) -> String {
    if title.ends_with(']') && *episodes != Episodes::None {
        let latin = title
            .split(['[', ']'])
            .map(str::trim)
            .rfind(|part| part.contains(|c: char| c.is_ascii_alphabetic()));
        if let Some(part) = latin.filter(|_| title.contains("][") || !title.contains('[')) {
            return part.to_owned();
        }
    }
    match (episodes, NUMBER_BEFORE.captures(&title)) {
        // A sequel's number ("Show - 2 - S01E05") stays, as do ones too low to count to it.
        (Episodes::Standard { episodes, .. }, Some(caps))
            if caps[2].len() > 1 && caps[2].parse().ok() >= episodes.first().copied() =>
        {
            caps[1].to_owned()
        }
        _ => title,
    }
}
