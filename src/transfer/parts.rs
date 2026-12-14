//! A part of a season after the first ("Season 3 Part 2"): its files may number their episodes
//! the season's way (part 2 as episodes 12 to 22) or from 1 within the part (01 to 11). Numbers
//! that read as the season's first episodes could be either, so nothing is guessed: the
//! download stays behind.

use super::*;
use crate::release::Episodes;

/// Why a download of a part of a season after the first stays behind: its videos' numbers, read
/// as the season's own, start no higher than how many there are, so they may be the part's own
/// numbering from 1. None for any other download, or numbers past the season's start.
pub(super) async fn numbered_within(
    pool: &SqlitePool,
    row: &Row,
    paths: &[(&TorrentFile, Vec<&str>)],
) -> anyhow::Result<Option<Stop>> {
    let Some(Target::Series { season, .. }) = row.target() else {
        return Ok(None);
    };
    let part = match crate::release::parse(&row.title).episodes {
        Episodes::SeasonPart { season: s, part } if s == season && part > 1 => part,
        _ => return Ok(None),
    };
    let wanted = match row.target() {
        Some(target) => crate::search::load_wanted(pool, target).await?,
        None => None,
    };
    let Some(wanted) = wanted else {
        return Ok(None);
    };
    let order = crate::search::episode_order(pool, &wanted).await?;
    let names = paths.iter().filter_map(|(file, parts)| {
        let (name, folders) = parts.split_last()?;
        let left_out = !has_extension(&file.path, VIDEO)
            || is_extra(parts)
            || in_extras_folder(folders)
            || (season > 0 && copies::in_specials_folder(folders));
        (!left_out).then_some(*name)
    });
    let numbers = in_season(&order, season, names);
    Ok(match numbers.first() {
        Some(&first) if first <= numbers.len() as i64 => Some(Stop::Fail(format!(
            "it's part {part} of season {season}, and its files are numbered from {first:02}, \
             which may be the part's own numbering as well as the season's: which episodes of \
             season {season} they are can't be told, so none come home"
        ))),
        _ => None,
    })
}

/// The episode numbers videos named `names` give in `season`, in order, each once: as the
/// season's own, or counted from the series' first episode when only that fits `order`
/// ([`copies::numbering`]).
fn in_season<'a>(
    order: &[(i64, i64)],
    season: i64,
    names: impl Iterator<Item = &'a str>,
) -> Vec<i64> {
    let (mut numbers, mut from_first) = (Vec::new(), Vec::new());
    for name in names {
        match crate::release::parse(name).episodes {
            Episodes::Standard {
                season: s,
                episodes,
            } if s == season => numbers.extend(episodes),
            Episodes::Absolute(found) => from_first.extend(found),
            _ => {}
        }
    }
    let mapped = match copies::numbering(order, season, &from_first) {
        Ok(copies::Numbering::FromFirst) => copies::from_first(order, season, &from_first),
        _ => None,
    };
    numbers.extend(mapped.unwrap_or(from_first));
    numbers.retain(|&n| n > 0);
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dr Stone's order: 24, 11 and 22 episodes.
    fn order() -> Vec<(i64, i64)> {
        [(1, 24), (2, 11), (3, 22)]
            .into_iter()
            .flat_map(|(season, count)| (1..=count).map(move |e| (season, e)))
            .collect()
    }

    #[test]
    fn numbers_are_read_as_the_season_s_own_or_from_the_first_episode() {
        let read = |names: &[&str]| in_season(&order(), 3, names.iter().copied());
        assert_eq!(
            read(&["Dr Stone - S03E12.mkv", "Dr Stone - S03E13.mkv"]),
            [12, 13]
        );
        assert_eq!(read(&["Dr Stone - 01.mkv", "Dr Stone - 02.mkv"]), [1, 2]);
        // 47 and 48 counted from the series' first are season 3's 12th and 13th.
        assert_eq!(read(&["Dr Stone - 47.mkv", "Dr Stone - 48.mkv"]), [12, 13]);
        // Another season's, and names with no number, give none.
        assert!(read(&["Dr Stone - S02E01.mkv", "Dr Stone.mkv"]).is_empty());
    }
}
