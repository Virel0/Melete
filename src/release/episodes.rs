//! The episodes a release name holds: single, crossed, daily, absolute, batches and whole seasons.

use super::*;

/// Episodes found in a name, and where in it they start and end.
type Found = (Episodes, Option<(usize, usize)>);

/// The episodes a name holds, and where in it they start and end.
pub(super) fn episodes(rest: &str, anime_style: bool) -> Found {
    let rest = &spaced(rest);
    season_episodes(rest)
        .or_else(|| dated_or_bare(rest))
        .or_else(|| anime_numbers(rest, anime_style))
        .or_else(|| whole_seasons(rest))
        .unwrap_or((Episodes::None, None))
}

/// A name written without spaces ("Show_-_06_[720p]", "Show.-.09.[720p]"), with them, each at
/// the same place.
fn spaced(rest: &str) -> String {
    if rest.contains(' ') {
        return rest.to_owned();
    }
    if rest.contains(".-.") {
        rest.replace(['_', '.'], " ")
    } else {
        rest.replace('_', " ")
    }
}

/// A resolution or a year: never an episode's number.
fn resolution_like(number: i64) -> bool {
    matches!(number, 360 | 480 | 540 | 576 | 720 | 1080 | 2160) || (1900..=2099).contains(&number)
}

/// Whether what follows a number makes it a resolution ("1080p"), not "01Pilot".
fn of_lines(after: &str) -> bool {
    after.starts_with(['p', 'P', 'i', 'I']) && !after[1..].starts_with(char::is_alphabetic)
}

/// An episode's number, unless it's a resolution ("EP 1080p").
fn numbered(rest: &str, number: regex::Match) -> Option<i64> {
    if of_lines(&rest[number.end()..]) {
        return None;
    }
    number.as_str().parse().ok()
}

/// A season and episodes: "S01E02", "S01E02-E03", "Season 1 Episode 2", "1x02", "[Cap.102]".
fn season_episodes(rest: &str) -> Option<Found> {
    for pattern in [&SEASON_EPISODE, &SEASON_EPISODE_WORDS] {
        let Some(caps) = pattern.captures(rest) else {
            continue;
        };
        let number = caps.get(2).expect("the episode group is not optional");
        let Some(first) = numbered(rest, number) else {
            continue;
        };
        let season: i64 = caps[1].parse().ok()?;
        let start = caps.get(0).expect("a match has group 0").start();
        // A recap or a special between two episodes ("S01E11.5 [SP]"): neither of them.
        if HALF.is_match(&rest[number.end()..]) {
            return Some((Episodes::None, Some((start, number.end()))));
        }
        let (more, end) = more_episodes(rest, number.end(), season, first, false);
        let episodes: Vec<i64> = std::iter::once(first).chain(more).collect();
        let whole = OF_ALL.captures(&rest[end..]).is_some_and(|all| {
            first == 1 && episodes.len() > 1 && all[1].parse() == Ok(episodes.len())
        });
        let found = if whole {
            Episodes::Seasons(vec![season])
        } else {
            Episodes::Standard { season, episodes }
        };
        return Some((found, Some((start, end))));
    }
    if let Some(caps) = CAP_EPISODE.captures(rest) {
        let number = |i: usize| caps.get(i).and_then(|m| m.as_str().parse::<i64>().ok());
        let (season, first) = (number(1)?, number(2)?);
        let last = match (number(3), number(4)) {
            (Some(s), Some(last)) if s == season && last > first => last,
            (None, _) => first,
            _ => return None,
        };
        let whole = caps.get(0).expect("a match has group 0");
        // The season may be named before it too: "Show - Temporada 1 [HDTV][Cap.104]".
        let named = SEASON_ONE.captures(&rest[..whole.start()]);
        let start = named.as_ref().map_or(whole.start(), start_of);
        let other = named.is_some_and(|caps| season_of(&caps) != Some(season));
        // "Temporada 2 [Cap.105]": which season isn't clear.
        if other {
            return Some((Episodes::None, Some((start, whole.end()))));
        }
        let episodes = (first..=last).collect();
        return Some((
            Episodes::Standard { season, episodes },
            Some((start, whole.end())),
        ));
    }
    crossed(rest)
}

/// Where a match starts.
fn start_of(caps: &regex::Captures) -> usize {
    caps.get(0).expect("a match has group 0").start()
}

/// The season a match of [`SEASON_ONE`] names.
fn season_of(caps: &regex::Captures) -> Option<i64> {
    let number = caps.name("season").or(caps.name("worded"))?;
    number.as_str().parse().ok()
}

/// "1x02", with more after it ("1x02-1x03", "1x02x03").
fn crossed(rest: &str) -> Option<Found> {
    let caps = [&CROSS_EPISODE, &CROSS_SHORT]
        .into_iter()
        .filter_map(|pattern| pattern.captures(rest))
        .min_by_key(start_of)?;
    let start = start_of(&caps);
    let number = caps.get(2).expect("the episode group is not optional");
    // A film called "10x10": nothing before it, and its year right after.
    let after = rest[number.end()..].trim_start_matches(is_separator);
    if start == 0 && years(after).first().is_some_and(|(at, _)| *at == 0) {
        return None;
    }
    // "Top Gear - 4x4 - Special" is about a car.
    if &caps[1] == "4" && number.as_str() == "4" {
        return None;
    }
    let season: i64 = caps[1].parse().ok()?;
    let first: i64 = number.as_str().parse().ok()?;
    // A picture's size ("2020x858"), not a year's season.
    if season >= 1900 && first > 366 {
        return None;
    }
    let (more, end) = more_episodes(rest, number.end(), season, first, true);
    let episodes = std::iter::once(first).chain(more).collect();
    Some((Episodes::Standard { season, episodes }, Some((start, end))))
}

/// A date for a daily show, or an episode number with no season.
fn dated_or_bare(rest: &str) -> Option<Found> {
    if let Some(caps) = DAILY.captures(rest) {
        let whole = caps.get(0).expect("a match has group 0");
        return Some((
            Episodes::Daily(format!("{}-{}-{}", &caps[1], &caps[2], &caps[3])),
            Some((whole.start(), whole.end())),
        ));
    }
    // An episode number with no season ("E05", "Ep05-06", "Episode 5"): numbered from the first
    // episode, and never a movie.
    let caps = BARE_EPISODE.captures(rest)?;
    let whole = caps.get(0).expect("a match has group 0");
    let number = caps.get(1).or(caps.get(2))?;
    let first: i64 = number.as_str().parse().ok()?;
    let (more, end) = more_episodes(rest, number.end(), 1, first, false);
    let episodes = std::iter::once(first).chain(more).collect();
    Some((
        Episodes::Absolute(episodes),
        Some((whole.start(), end.max(whole.end()))),
    ))
}

/// An anime batch ("01-12") or absolute episode, where the name allows anime numbering: a
/// fansub name ("[Group] Show - 05"), or one with no year at all (a year means "Mission
/// Impossible - 7 (2023)" could be a movie), or only a year right before it ("Show (2011) -
/// 141").
fn anime_numbers(rest: &str, anime_style: bool) -> Option<Found> {
    if !anime_style && !years(rest).is_empty() {
        let start = YEAR_THEN_NUMBER.find(rest)?.start();
        let from = start + "(2011)".len();
        let (found, (first, end)) =
            dashed(&rest[from..], false).and_then(|(e, s)| Some((e, s?)))?;
        return Some((found, Some((from + first, from + end))));
    }
    batch(rest)
        .or_else(|| dashed(rest, anime_style))
        .or_else(|| {
            anime_style
                .then(|| undashed(rest))
                .flatten()
                .filter(|(_, span)| span.is_some_and(|(start, _)| start > 0))
        })
}

/// A number that belongs to the word before it ("Season 02", "Vol. 1-13").
fn anothers(rest: &str, at: usize) -> bool {
    NUMBERS_ANOTHER.is_match(&rest[..at])
}

/// Whether " - 11 - 511 " is an episode and its title ("511 Kinderheim"): a spaced hyphen, and
/// a word after the second number.
fn titled(numbers: &str, after: &str) -> bool {
    numbers.matches(" - ").count() > 1 && after.starts_with(char::is_alphabetic)
}

/// "(01-12)", " - 01 ~ 12", " 001-574 ", " 1-13 ".
fn batch(rest: &str) -> Option<Found> {
    if let Some(caps) = BATCH.captures(rest) {
        let whole = caps.get(0).expect("a match has group 0");
        let number = |groups: [usize; 3]| {
            groups
                .into_iter()
                .find_map(|i| caps.get(i))
                .and_then(|m| m.as_str().parse::<i64>().ok())
        };
        if let (Some(first), Some(last)) = (number([1, 3, 5]), number([2, 4, 6]))
            && last > first
            && !resolution_like(first)
            && !resolution_like(last)
            && !(caps.get(5).is_some() && anothers(rest, whole.start()))
            && !(caps.get(3).is_some() && titled(whole.as_str(), &rest[whole.end()..]))
        {
            return Some((
                Episodes::Absolute((first..=last).collect()),
                Some((whole.start(), whole.end())),
            ));
        }
    }
    let caps = FROM_FIRST.captures(rest)?;
    let whole = caps.get(0).expect("a match has group 0");
    let last: i64 = caps["last"].parse().ok()?;
    (last > 1 && !resolution_like(last) && !anothers(rest, whole.start())).then(|| {
        (
            Episodes::Absolute((1..=last).collect()),
            Some((whole.start(), whole.end())),
        )
    })
}

/// " - 05". The first number, unless a word follows it and a later one ends there: then the
/// first may be the title's ("Show - 100 Years Quest - 01") or the later the episode's name's
/// ("Show - 345 Head to Head - 2"). The one written with a zero is the episode's; else a
/// fansub's is its last, and any other name doesn't say.
fn dashed(rest: &str, anime_style: bool) -> Option<Found> {
    let numbers: Vec<regex::Captures> = ABSOLUTE
        .captures_iter(rest)
        .filter(|caps| caps["number"].parse().is_ok_and(|n| !resolution_like(n)))
        .collect();
    let ends = |caps: &&regex::Captures| {
        let whole = caps.get(0).expect("a match has group 0");
        whole.as_str().ends_with(['[', '('])
            || matches!(
                rest[whole.end()..].chars().next(),
                None | Some('[' | '(' | '-')
            )
    };
    let first = numbers.first()?;
    let last = numbers.iter().find(ends).unwrap_or(first);
    let padded = |caps: &regex::Captures| caps["number"].starts_with('0');
    let (caps, unclear) = if std::ptr::eq(first, last) || padded(first) {
        (first, false)
    } else {
        let by_a_fansub = anime_style && last["number"].len() > 1;
        (last, !padded(last) && !by_a_fansub)
    };
    let whole = caps.get(0).expect("a match has group 0");
    // A half episode matches no numbered episode; the title still ends here.
    let episodes = match caps.name("half") {
        Some(_) => Episodes::None,
        None if unclear => Episodes::None,
        None => Episodes::Absolute(vec![caps["number"].parse().ok()?]),
    };
    Some((episodes, Some((whole.start(), whole.end()))))
}

/// A fansub's number without a dash: "Show [05]", and "Show 07 (1280x720) [6B7FD717]" on one
/// file, as "Mob Psycho 100 [1080p]" may be a whole show.
fn undashed(rest: &str) -> Option<Found> {
    let trailing = CHECKSUM.is_match(rest).then_some(&TRAILING);
    [Some(&BRACKETED), trailing]
        .into_iter()
        .flatten()
        .find_map(|pattern| {
            pattern.captures_iter(rest).find_map(|caps| {
                let whole = caps.get(0).expect("a match has group 0");
                let number: i64 = caps["number"].parse().ok()?;
                let spaced = whole.as_str().starts_with(char::is_whitespace);
                let taken = !resolution_like(number)
                    && !NOT_AN_EPISODE.is_match(&rest[..whole.start()])
                    && !(spaced && anothers(rest, whole.start()));
                taken.then(|| {
                    (
                        Episodes::Absolute(vec![number]),
                        Some((whole.start(), whole.end())),
                    )
                })
            })
        })
}

/// Whole seasons: every season, a range, a list, or one season. Its extras or subtitles alone
/// are none of them.
fn whole_seasons(rest: &str) -> Option<Found> {
    let (episodes, span) = named_seasons(rest)?;
    let alone = span.is_some_and(|(_, end)| {
        // The separator the season's match took is part of what follows it.
        let from = rest[..end].trim_end_matches(is_separator).len();
        NOT_THE_SEASON.is_match(&rest[from..])
    });
    Some((if alone { Episodes::None } else { episodes }, span))
}

fn named_seasons(rest: &str) -> Option<Found> {
    if let Some(m) = COMPLETE_SERIES.find(rest) {
        return Some((Episodes::CompleteSeries, Some((m.start(), m.end()))));
    }
    if let Some(caps) = SEASON_RANGE.captures(rest) {
        let (first, last): (i64, i64) = (caps["first"].parse().ok()?, caps["last"].parse().ok()?);
        // "S3 - 15" and "Season 2 - 05" are an episode of one season.
        let episode = caps.name("gap").is_some_and(|gap| {
            gap.as_str().contains(char::is_whitespace)
                && (caps.name("letter").is_some() || caps["last"].starts_with('0'))
        });
        if last > first && !episode {
            let whole = caps.get(0).expect("a match has group 0");
            return Some((
                Episodes::Seasons((first..=last).collect()),
                Some((whole.start(), whole.end())),
            ));
        }
    }
    for list in [&SEASON_LIST, &SEASON_PLUS, &SEASON_AND] {
        if let Some(caps) = list.captures(rest) {
            let mut seasons: Vec<i64> = caps[1]
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            seasons.sort_unstable();
            seasons.dedup();
            // "Season 1 and 10 bit": only the next season follows an "and".
            if std::ptr::eq(list, &SEASON_AND) && !matches!(seasons[..], [a, b] if b == a + 1) {
                continue;
            }
            let whole = caps.get(0).expect("a match has group 0");
            return Some((
                Episodes::Seasons(seasons),
                Some((whole.start(), whole.end())),
            ));
        }
    }
    if let Some(found) = season_part(rest) {
        return Some(found);
    }
    if let Some(caps) = SEASON_ONE.captures(rest) {
        let whole = caps.get(0).expect("a match has group 0");
        // "Open.Season.2.2008" is a movie: a year right after the number.
        // "Show S01 2023" isn't one.
        let after = rest[whole.end()..].trim_start_matches(is_separator);
        let year_follows =
            caps.name("letter").is_none() && years(after).first().is_some_and(|(at, _)| *at == 0);
        // A part of the season not read above ("Season 3 Part X") is no whole season.
        if PART_WORD.is_match(after) {
            return Some((Episodes::None, Some((whole.start(), whole.end()))));
        }
        let number = caps.name("season").or(caps.name("worded"))?;
        let one_episode = NUMBER_AFTER
            .captures(&rest[number.end()..])
            .filter(|c| c.name("unit").is_none())
            .and_then(|c| c[1].parse().ok())
            .is_some_and(|n| !resolution_like(n));
        if one_episode {
            return Some((Episodes::None, Some((whole.start(), whole.end()))));
        }
        if !year_follows {
            let season = number.as_str().parse().ok()?;
            return Some((
                Episodes::Seasons(vec![season]),
                Some((whole.start(), whole.end())),
            ));
        }
    }
    None
}

/// A part of one season ("Season 3 Part 2", "S03 Cour 2"); parts joined in a row from the
/// first to the last named ("Parts 1-2", "Part 1 & 2") are the whole season, and parts joined
/// any other way are read as nothing.
fn season_part(rest: &str) -> Option<Found> {
    let caps = SEASON_PART.captures(rest)?;
    let number = caps.get(3).expect("the part group is not optional");
    if CHANNELS_AFTER.is_match(&rest[number.end()..]) {
        return None;
    }
    let whole = caps.get(0).expect("a match has group 0");
    let span = Some((whole.start(), whole.end()));
    let season: i64 = caps[1].parse().ok()?;
    let part = part_number(&caps[3]);
    let episodes = match (part, caps.name("last").map(|m| part_number(m.as_str()))) {
        // How many volumes a season has isn't known, so a run of them isn't the season.
        (Some(1), Some(Some(last))) if last > 1 && caps.name("volume").is_none() => {
            Episodes::Seasons(vec![season])
        }
        (Some(part), None) if part > 0 => Episodes::SeasonPart { season, part },
        _ => Episodes::None,
    };
    Some((episodes, span))
}

/// A part's number: digits, a word ("Two") or a Roman numeral ("II"), up to four.
fn part_number(word: &str) -> Option<i64> {
    match word.to_ascii_lowercase().as_str() {
        "one" | "i" => Some(1),
        "two" | "ii" => Some(2),
        "three" | "iii" => Some(3),
        "four" | "iv" => Some(4),
        digits => digits.parse().ok(),
    }
}

/// More episodes of the same season after the first: "E02", "-E03", "-03", "+E02", " - S01E03",
/// ".1x03", repeated. A bare number needs a dash right before it and nothing alphanumeric after
/// ("S01E02-720p" isn't a range), one marked "E" after a space or a dot has to be the next
/// ("S01E01 E02"), and anything else ("S03E07.42", "S01E01.1080i") ends the list. Only a first
/// episode written "1x02" (`crossed`) goes on with an "x": "S04E02.4x3" is a picture's shape and
/// "S01E05 - x264" a codec.
pub(super) fn more_episodes(
    rest: &str,
    mut at: usize,
    season: i64,
    first: i64,
    crossed: bool,
) -> (Vec<i64>, usize) {
    let mut found = Vec::new();
    let mut last = first;
    while let Some(caps) = ONE_MORE.captures(&rest[at..]) {
        let between = caps.name("between").map_or("", |m| m.as_str());
        let x = caps.name("x").is_some();
        let marked = caps.name("marked").is_some() || x;
        let named: Option<i64> = caps
            .name("season")
            .or(caps.name("cross"))
            .and_then(|m| m.as_str().parse().ok());
        let number = caps.name("number").expect("a match has a number");
        let after = &rest[at + number.end()..];
        let Ok(n) = number.as_str().parse::<i64>() else {
            break;
        };
        // "1x02x03", "1x02-x03", "1x02-1x03", "2x8-2x9", but not "1x02-x264" nor "4x01 - 4x4
        // Challenge".
        let of_the_list = match (named, number.len()) {
            (None, digits) => matches!(between, "" | "-") && digits == 2,
            (Some(_), digits) => digits > 1 || between == "-",
        };
        let next = match (marked, between) {
            _ if named.is_some_and(|s| s != season) || n <= last => false,
            _ if x && !(crossed && of_the_list) => false,
            (true, "" | "-" | "+") => !of_lines(after),
            // "S01E01 - S01E08 1080p"; "S01E05 - S01E10 Recap" is an episode about another.
            (true, _) if between.contains('-') || named.is_some() => {
                n == last + 1 || tags_follow(after)
            }
            (true, _) => n == last + 1,
            (false, "-" | "+") => {
                !after.starts_with(|c: char| c.is_ascii_alphanumeric()) && !resolution_like(n)
            }
            (false, _) => false,
        };
        if !next {
            break;
        }
        // "E01-03" and "E01-E03" are ranges; "E01E02" and "S01E01.S01E02" list.
        if between.contains('-') && n > last + 1 {
            found.extend(last + 1..n);
        }
        found.push(n);
        last = n;
        at += number.end();
    }
    (found, at)
}

/// Whether tags or nothing come after an episode's number, rather than its name.
fn tags_follow(after: &str) -> bool {
    let after = after.trim_start_matches([' ', '.', '_']);
    after.is_empty()
        || after.starts_with(['[', '(']) && !after[1..].starts_with(char::is_alphabetic)
        || first_strong(after, 0) == Some(0)
}
