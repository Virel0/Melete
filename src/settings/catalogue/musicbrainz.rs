//! MusicBrainz's settings: matching music, the covers of music not in the library that a search
//! for a request may show, artists' portraits, and For You from ListenBrainz, which go by the
//! MusicBrainz ids matching gives. Beside them, music to request found on Deezer
//! ([`crate::deezer`]), and album covers looked up by name there and then on Apple's iTunes, for
//! albums with none of their own and none from the Cover Art Archive ([`crate::named_covers`]),
//! which needs no MusicBrainz.

use super::*;

pub(super) const MUSICBRAINZ: Service = Service {
    key: "musicbrainz",
    name: "MusicBrainz",
    group: Group::Metadata,
    purpose: "Matching music, its covers and artists' portraits",
    about: "Matching music, album covers, and looking up music to request. Album and track names leave the server.",
    fields: &[
        field(
            "MELETE_MUSICBRAINZ",
            "Match music to MusicBrainz",
            "One request a second; no account needed.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_SEARCH_COVERS",
            "Show covers of music not in the library",
            "In searches for music to request. Fetched once by the server from the Cover Art Archive (coverartarchive.org and archive.org), which sees the release group's id and the server's address, and cached: only those a search showed, for 30 days, 2000 at most. Needs MusicBrainz matching on.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_ARTIST_PORTRAITS",
            "Show artists' portraits",
            "In searches for music to request and for the library's artists, from Wikimedia Commons, with their author and licence. The artist's MusicBrainz id goes to MusicBrainz for its Wikidata link, that item's id to wikidata.org for its image, and the image's file name to commons.wikimedia.org and its picture hosts (upload.wikimedia.org, thumb.wikimedia.org), which see the server's address. The library's artists are looked up in the background, 20 an hour; one with artist.jpg or folder.jpg in the folder above their albums has that picture instead and isn't looked up. The portrait is fetched once and cached: those a search showed for 30 days, 2000 at most, and the library's artists while they're in it. Needs MusicBrainz matching on.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_LISTENBRAINZ",
            "For You from ListenBrainz",
            "Songs for each person from what they've played, some in the library to play and some not, to request, from ListenBrainz's open listening data. Only MusicBrainz ids leave the server: those of the recordings and artists each person played most in the last 90 days go to labs.api.listenbrainz.org, for the recordings and artists listened to alongside them; those of the closest artists alongside go to api.listenbrainz.org, for their most listened-to recordings, and so do those of the recordings suggested, for their artists and album. Never a name, an account, play counts, titles or anything else about the household; no ListenBrainz account is used. Each person's list is made in the background, again at most once a day while what they play changes, a few people an hour at one request a second; answers are kept a week. Covers of songs to request need covers of music not in the library on. Turned off, every list and kept answer is forgotten. Needs MusicBrainz matching on.",
            Input::Toggle { on: "on" },
        ),
    ],
};

pub(super) const DEEZER_SEARCH: Service = Service {
    key: "deezer_search",
    name: "Music search on Deezer",
    group: Group::Metadata,
    purpose: "Finding music to request quickly, the best known first",
    about: "Finding artists, albums and songs to request on Deezer: quicker than MusicBrainz, forgiving of typos, and with the best known first. The words typed in a search go to api.deezer.com, which sees the server's address, and so does Deezer's id for what someone asks for; nothing else about who searched or asked leaves the server, and no account is used. To hide the server's address from Deezer too, switch on “Deezer through the proxy” under Proxy: Deezer is then only ever asked through the proxy. What's asked for is still wanted by its MusicBrainz id, so MusicBrainz, which must be on for artists and albums, is asked for the one Deezer means, again in the background when it doesn't answer: an artist by their albums, an album by its title and artist or its barcode, a song by its recording code (or it's wanted by its title and artist). When Deezer doesn't answer, MusicBrainz is searched as before. Turned off, nothing is asked of Deezer.",
    fields: &[
        field(
            "MELETE_DEEZER_SEARCH",
            "Find music on Deezer",
            "No account needed.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_DEEZER_PICTURES",
            "Show Deezer's covers and artists' pictures",
            "For music found there that isn't in the library. Each is fetched once by the server from Deezer's image server (dzcdn.net), which sees which picture and the server's address (the proxy's, with Deezer switched on there), and cached: only those a search showed, for 30 days, 2000 at most. Needs finding music on Deezer on.",
            Input::Toggle { on: "on" },
        ),
    ],
};

pub(super) const ALBUM_COVERS: Service = Service {
    key: "album_covers",
    name: "Album covers by name",
    group: Group::Metadata,
    purpose: "Covers for albums that have none, from Deezer or Apple",
    about: "Covers for albums in the library with no image in their folder, no picture in their tracks' tags and none from the Cover Art Archive, such as mixtapes. Each such album's artist and title, and nothing else, go to Deezer's search (api.deezer.com), and to Apple's iTunes search (itunes.apple.com) only when Deezer has none; a cover is used only when its artist and title are the album's. The cover is fetched once from that service's image server (Deezer's dzcdn.net, Apple's mzstatic.com), which sees the server's address, and kept. Turned off, nothing more is looked up, and covers already found are still shown.",
    fields: &[field(
        "MELETE_COVERS_BY_NAME",
        "Look up missing album covers by name",
        "In the background, 20 albums an hour; each album is asked about once, and again after 90 days when neither had a cover. No account needed.",
        Input::Toggle { on: "on" },
    )],
};
