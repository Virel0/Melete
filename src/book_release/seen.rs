//! How far a comic series has come out, as release names show it, for following its new
//! volumes without MangaUpdates. A name counts only when what comes before its volume is the
//! series' name exactly (colour words left out on both sides), so "Berserk Deluxe Edition v03"
//! or "[Group] Berserk v42" never counts for Berserk, and only when it's in the language the
//! comic is wanted in, as another language's editions number their volumes their own way.

use super::{VOLUMES, Wanted, other_language, parse};
use crate::books::colour::without_colour_words;
use crate::search::comparable;

/// The last whole volume release `name` holds of the wanted comic series, when the name is
/// the series' exactly and in the language wanted; None otherwise, and for chapters.
pub fn series_volume(name: &str, wanted: &Wanted) -> Option<i64> {
    let release = parse(name);
    let (_, last) = release.volumes.as_ref()?;
    let marker = VOLUMES.find(name)?;
    let before = &name[..marker.start()];
    let series = comparable(&without_colour_words(&wanted.title));
    if series.is_empty() || comparable(&without_colour_words(before)) != series {
        return None;
    }
    if other_language(wanted, &release).is_some() {
        return None;
    }
    let whole = last.value.floor() as i64;
    (whole >= 1).then_some(whole)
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
