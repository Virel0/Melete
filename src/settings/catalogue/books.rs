//! Books' outside services: Open Library, for finding books to request ([`crate::open_library`]).

use super::*;

pub(super) const OPEN_LIBRARY: Service = Service {
    key: "open_library",
    name: "Open Library",
    group: Group::Metadata,
    purpose: "Finding books and audiobooks to request",
    about: "Finding books and audiobooks to request by their title and author. The title and author typed in a search go to openlibrary.org, which sees the server's address; nothing else about who searched leaves the server. Each work found is kept with its editions' ISBNs, so a request takes its title and author from Open Library and a download can be checked against them later; works no request names are forgotten 30 days after a search last listed them. One request a second at most. Turned off, nothing is asked, and books are asked for by their title and author as typed.",
    fields: &[field(
        "MELETE_OPEN_LIBRARY",
        "Find books on Open Library",
        "No account needed.",
        Input::Toggle { on: "on" },
    )],
};
