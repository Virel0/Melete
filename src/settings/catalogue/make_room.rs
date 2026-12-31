//! Make room's settings: the studios to count as major beside the built-in list, and the
//! automatic mode (off by default), with the space to keep free and its daily cap.

use super::*;

pub(super) const MAKE_ROOM: Service = Service {
    key: "make_room",
    name: "Make room",
    group: Group::Library,
    purpose: "Suggestions for freeing space",
    about: "Suggestions for freeing space in Movies, Series and Anime: titles to delete, swap for a smaller release, or compress, with the space each frees. A major studio's titles are suggested less, as are titles popular on TMDB, films of a series someone follows, series still airing, titles watched lately, by several people or more than once, or well rated; a title only people who've stopped using Melete watched counts as unwatched; with the local AI on, a title that fits someone's taste is never suggested for deleting; nothing anyone is watching, has on their list or asked for lately is suggested. An automatic mode, off by default, can act by itself when a library's disk runs low, only moving files to the trash. Worked out on the server from what it knows; nothing leaves it but the automatic mode's alerts, which go only where alerts are set up.",
    fields: &[
        field(
            "MELETE_MAJOR_STUDIOS",
            "More major studios",
            "Names to count as major studios besides the built-in list (Disney, Warner Bros., Universal, Paramount, Sony and the major anime studios among them), separated by commas. A name matches a company's name containing it, in any case.",
            Input::Text,
        ),
        field(
            "MELETE_MAKE_ROOM_AUTO",
            "Automatic mode",
            "Off by default. When on, and a library's disk has less free than the level below, Make room acts on that disk's suggestions by itself, the strongest first, until what it expects to free covers the shortfall: compressing a title when it can, else swapping it for a smaller release while downloads are on, else moving it to its library's trash, only when that's what's suggested. Space in the trash counts as on its way back. Nothing is ever deleted: the trash keeps files 30 days. Each time it acts, an alert lists what it did (when alerts are set up), and each action can be undone on the Make room page. A disk it can't measure is left alone.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_MAKE_ROOM_AUTO_AREAS",
            "Acts on",
            "Which titles the automatic mode may act on by itself. The rest are still suggested on the Make room page, for you to decide. Anime counts films in a library with the anime category too.",
            Input::Choice {
                options: crate::make_room::auto::CHOICES,
            },
        ),
        field(
            "MELETE_MAKE_ROOM_AUTO_FREE_GB",
            "Keep free (GB)",
            "The automatic mode acts when a library's disk has less free than this many gigabytes, and frees only what brings it back. Without a number it does nothing.",
            Input::Number,
        ),
        field(
            "MELETE_MAKE_ROOM_AUTO_DAILY",
            "Most titles a day",
            "The most titles the automatic mode acts on in any 24 hours: 3 when empty, at most 20; 0 stops it.",
            Input::Number,
        ),
    ],
};
