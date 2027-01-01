//! Books' outside services: Open Library, for finding books to request ([`crate::open_library`]),
//! and MangaUpdates, for finding manga ([`crate::mangaupdates`]).

use super::*;

pub(super) const OPEN_LIBRARY: Service = Service {
    key: "open_library",
    name: "Open Library",
    group: Group::Metadata,
    purpose: "Finding books and audiobooks to request, and books' series",
    about: "Finding books and audiobooks to request by their title and author. The title and author typed in a search go to openlibrary.org, which sees the server's address; nothing else about who searched leaves the server. Each work found is kept with its editions' ISBNs, so a request takes its title and author from Open Library and a download can be checked against them later; works no request or wanted book names are forgotten 30 days after a search last listed them. A wanted book's cover is fetched from covers.openlibrary.org by its cover id the first time an admin's list shows it (Open Library may hand it over from the Internet Archive's archive.org, which then sees the server's address too) and kept on the server. With the library's books switched on too, the title, first author and ISBN of each book whose own file names no series go there once, to find its series; a book it has none for is asked about again after 90 days. One request a second at most. Turned off, nothing is asked, books are asked for by their title and author as typed, covers kept already are still shown, and series found stay.",
    fields: &[
        field(
            "MELETE_OPEN_LIBRARY",
            "Find books on Open Library",
            "No account needed.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_OPEN_LIBRARY_SERIES",
            "Look up the series of books in the library",
            "In the background, 60 books an hour: each book's title, first author and ISBN go to openlibrary.org once, so a trilogy is together and in order even when its files don't say so. Without this, books are grouped by their titles alone. Needs finding books on Open Library on.",
            Input::Toggle { on: "on" },
        ),
    ],
};

pub(super) const MANGAUPDATES: Service = Service {
    key: "mangaupdates",
    name: "MangaUpdates",
    group: Group::Metadata,
    purpose: "Finding manga to request",
    about: "Finding manga, manhwa and manhua series to request by their title. The words typed in a search go to api.mangaupdates.com, which sees the server's address, and so does the id of a series someone asks for, whose page is read once a week at most for its volume count, whether it's complete, and a coloured edition listed as a series of its own (asked for instead when the request is for colour). Nothing else about who searched or asked leaves the server. What's found is kept; series nothing names are forgotten 30 days after a search last listed them. One request a second at most. Turned off, nothing is asked, and comics are asked for by the series' name as typed. Series data from MangaUpdates (mangaupdates.com).",
    fields: &[field(
        "MELETE_MANGAUPDATES",
        "Find manga on MangaUpdates",
        "No account needed.",
        Input::Toggle { on: "on" },
    )],
};
