//! How far a comic series has come out, as release names show it, for following its new
//! volumes without MangaUpdates. A name counts only when what comes before its volume is the
//! series' name exactly (colour words left out on both sides), so "Berserk Deluxe Edition v03"
//! or "[Group] Berserk v42" never counts for Berserk, and only when it's in the language the
//! comic is wanted in, as another language's editions number their volumes their own way.

use super::{CHAPTERS, VOLUMES, Wanted, other_language, parse};
use crate::books::colour::without_colour_words;
use crate::search::comparable;

/// Whether release `name` is the wanted comic series', exactly up to where its volume or
/// chapter is named at `marker`, and in the language wanted.
fn is_the_series(name: &str, marker: usize, wanted: &Wanted) -> bool {
    let series = comparable(&without_colour_words(&wanted.title));
    !series.is_empty()
        && comparable(&without_colour_words(&name[..marker])) == series
        && other_language(wanted, &parse(name)).is_none()
}

/// The last whole volume release `name` holds of the wanted comic series, when the name is
/// the series' exactly and in the language wanted; None otherwise, and for chapters.
pub fn series_volume(name: &str, wanted: &Wanted) -> Option<i64> {
    let (_, last) = parse(name).volumes?;
    let marker = VOLUMES.find(name)?.start();
    whole(last.value).filter(|_| is_the_series(name, marker, wanted))
}

/// The last whole chapter release `name` holds of the wanted comic series, as
/// [`series_volume`] reads volumes; None for a volume.
fn series_chapter(name: &str, wanted: &Wanted) -> Option<i64> {
    let (_, last) = parse(name).held?;
    let chapter = CHAPTERS.find(name)?.start();
    // "Vol.3 Ch.12": the series ends before the volume.
    let marker = VOLUMES
        .find(name)
        .map_or(chapter, |v| v.start().min(chapter));
    whole(last.value).filter(|_| is_the_series(name, marker, wanted))
}

/// A number's whole part, when it's one at least.
fn whole(number: f64) -> Option<i64> {
    Some(number.floor() as i64).filter(|n| *n >= 1)
}

/// The last whole chapter any of `names` holds of the wanted comic series.
pub fn last_chapter_seen<'a>(
    names: impl IntoIterator<Item = &'a str>,
    wanted: &Wanted,
) -> Option<i64> {
    names
        .into_iter()
        .filter_map(|name| series_chapter(name, wanted))
        .max()
}

/// The last whole volume any of `names` holds of the wanted comic series, as
/// [`series_volume`] reads them.
pub fn last_volume_seen<'a>(
    names: impl IntoIterator<Item = &'a str>,
    wanted: &Wanted,
) -> Option<i64> {
    names
        .into_iter()
        .filter_map(|name| series_volume(name, wanted))
        .max()
}

#[cfg(test)]
mod tests;
