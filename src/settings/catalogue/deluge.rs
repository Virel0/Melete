//! Deluge's settings: grabbing torrents on the download server, the room to keep there, and
//! when imported torrents are removed.

use super::*;

pub(super) const DELUGE: Service = Service {
    key: "downloads",
    name: "Deluge",
    group: Group::Downloading,
    purpose: "Grabbing torrents on the download server",
    about: "Grabbing torrents with Deluge on the download server, and removing them once imported when you choose to.",
    fields: &[
        field(
            "MELETE_DOWNLOADS",
            "Download torrents",
            "Off: searches still run, nothing is grabbed.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_DOWNLOAD_PREVIEWS",
            "Preview video downloads",
            "Off by default. Admins can ask Deluge for the files of one download and play a video over pinned SFTP. Melete can also verify pieces while a recent v1 torrent downloads. A piece can include bytes from adjacent files selected in Deluge. Only the chosen video's bytes go to the player. It keeps up to four piece tables in memory for up to six hours. The browser receives the video name and bytes. Imports and seeding continue as usual.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_DELUGE_URL",
            "Deluge's web UI",
            "Use the Deluge Web address as Melete reaches it, e.g. https://downloads.example/deluge. Leave out login details and query strings.",
            Input::Text,
        ),
        field(
            "MELETE_DELUGE_PASSWORD",
            "Web UI password",
            "Use the password for Deluge Web. Your provider may give SFTP a different password.",
            Input::Secret,
        )
        .needed_by(&["MELETE_DOWNLOADS"]),
        field(
            crate::downloads::FOLDER_SETTING,
            "Melete's folder",
            "Deluge's folder for what Melete downloads, such as /home/user/Completed/melete, inside the folder the download server's SFTP copies from. New torrents download there and Melete's label in Deluge moves finished ones there. What's in it that no torrent in Deluge holds is listed under Status and removed once nothing in it has changed for 7 days. Folders named melete-watch- followed by 32 hexadecimal digits are reserved for streaming and excluded from this cleanup. Empty: Deluge's own folders, and nothing is removed.",
            Input::Text,
        ),
        field(
            crate::downloads::MIN_FREE_SETTING,
            "Room to keep free on the download server, in GB",
            "Below it, admins are alerted (as set under Alerts), new grabs wait, and Melete removes its own torrents already in the library from Deluge, with their data, oldest first, until there's room; never one short of the seeding asked for below or by its indexer, unless the next setting is on. Empty: not watched.",
            Input::Number,
        ),
        field(
            crate::downloads::CUTS_SEEDING_SETTING,
            "Let low room cut seeding short",
            "Off (the default): a torrent is never removed for room before it has seeded as its indexer or the wait below asks, since a private tracker may ban an account that leaves early. On: when the torrents done seeding don't free enough room, Melete also removes its own torrents already in the library that are still seeding, with their data, those closest to their goal first.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::search::frame_rate::ALLOW_SETTING,
            "Take movies converted to a high frame rate",
            "Off: a movie release named as made up to 48, 50, 60 or 120 fps (60fps, interpolated) is turned down, as its invented frames may stutter on some players. Films really made so, such as Gemini Man, are always allowed. Series aren't affected.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::downloads::REMOVE_SETTING,
            "Remove a torrent once it's imported",
            "Only torrents Melete added, and only once everything they brought is in the library, never while copying or importing. With its data, Deluge deletes its files on the download server too. For an indexer set as a public or private tracker under Indexers, that decides when; this still decides whether its data goes.",
            Input::Choice {
                options: &[
                    Choice::new("never", "Never"),
                    Choice::new(
                        "kept_data",
                        "After import, keep its data on the download server",
                    ),
                    Choice::new("with_data", "After import, with its data"),
                ],
            },
        ),
        field(
            crate::downloads::RATIO_SETTING,
            "First wait for this share ratio",
            "For trackers that ask for seeding, such as 1 or 1.5. Empty to not wait for one; with a time as well, whichever comes first.",
            Input::Number,
        ),
        field(
            crate::downloads::SEED_HOURS_SETTING,
            "Or this many hours seeding",
            "Such as 72. Empty to not wait for a time.",
            Input::Number,
        ),
        field(
            crate::downloads::UNKNOWN_TRACKERS_SETTING,
            "Trackers not set as public or private",
            "For indexers not set as a public or private tracker under Indexers, and downloads from no indexer. Follow the general seeding settings (the default): such a torrent waits only for the ratio or hours above, so with neither set it can be removed right after import, including to make room. Wait as for a private tracker: it waits for a share ratio of 1 or two weeks seeding, whichever comes first, or for the ratio or hours above where they ask more. Pick that if any of your indexers might be a private tracker, as one may ban an account that leaves early.",
            Input::Choice {
                options: &[
                    Choice::new("general", "Follow the general seeding settings"),
                    Choice::new("private", "Wait as for a private tracker"),
                ],
            },
        ),
    ],
};
