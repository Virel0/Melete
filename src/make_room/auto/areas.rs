//! Which of the library's areas the automatic mode acts in.

use super::Suggestion;
use crate::settings::Choice as Setting;

/// The areas the automatic mode acts in: one of [`CHOICES`]' values.
pub const AREAS_SETTING: &str = "MELETE_MAKE_ROOM_AUTO_AREAS";

/// What [`AREAS_SETTING`] may be, the default first.
pub const CHOICES: &[Setting] = &[
    Setting::new("all", "Movies, shows and anime"),
    Setting::new("movies", "Movies only"),
    Setting::new("shows", "Shows only"),
    Setting::new("anime", "Anime only"),
    Setting::new("movies,shows", "Movies and shows"),
    Setting::new("movies,anime", "Movies and anime"),
    Setting::new("shows,anime", "Shows and anime"),
];

/// The areas chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Areas {
    pub movies: bool,
    pub shows: bool,
    /// Anime series, and films of a library with the anime category.
    pub anime: bool,
}

impl Areas {
    /// The areas a stored value names: all of them when there's none. One that isn't a choice
    /// names none, so nothing is acted on by a guess.
    pub(super) fn of(value: Option<&str>) -> Areas {
        let value = value.map(str::trim).filter(|v| !v.is_empty());
        let known = CHOICES.iter().any(|c| Some(c.value) == value);
        let has = |area: &str| match value {
            None | Some("all") => true,
            Some(value) => known && value.split(',').any(|v| v == area),
        };
        Areas {
            movies: has("movies"),
            shows: has("shows"),
            anime: has("anime"),
        }
    }

    /// Whether the title is in one of them.
    pub(super) fn hold(self, s: &Suggestion) -> bool {
        match (s.anime, s.kind) {
            (true, _) => self.anime,
            (false, "movie") => self.movies,
            (false, _) => self.shows,
        }
    }
}
