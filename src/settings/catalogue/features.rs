//! Melete's own features, set up on the Features page: they talk to nothing outside the server,
//! except the local AI's model downloads, which an admin turns on and starts by hand.

use super::*;

pub(super) const AUTO_DJ: Service = Service {
    key: "auto_dj",
    name: "Auto DJ",
    group: Group::Music,
    purpose: "Mixing one track into the next",
    about: "Mixing from one track into the next, like a DJ: Melete splits music into its parts (voice, drums, bass, guitar, other) with the stem separator and plans the transitions. Nothing leaves the server.",
    fields: &[field(
        "MELETE_AUTO_DJ",
        "Turn on Auto DJ",
        "Needs the stem separator (compose.stems.yaml) to split music into its parts.",
        Input::Toggle { on: "on" },
    )],
};

pub(super) const SCANS: Service = Service {
    key: "scans",
    name: "Library scans",
    group: Group::Library,
    purpose: "How often libraries are scanned whole",
    about: "How often every library is scanned whole, to find files put there by hand or by other tools. A whole scan lists every folder, which wakes sleeping disks; what Melete imports, and a folder an admin rescans, is picked up at once on its own. A folder holding a .ignore or .melete-ignore file is skipped, and what's recorded under it stays. Nothing leaves the server.",
    fields: &[
        field(
            "MELETE_SCAN_SCHEDULE",
            "Scan every library",
            "Every so many hours, such as 6h (the default) or 24h, or once a day at a time on the server's clock, such as 04:00.",
            Input::Text,
        ),
        field(
            "MELETE_SCAN_WATCH",
            "Watch the folders for changes",
            "Scans a title's folder about 30 seconds after something in it changes, without waiting for the schedule. Best effort: network and pooled filesystems often don't report changes, and a large library may need fs.inotify.max_user_watches raised, so the schedule still runs. Turning it on lists every folder once.",
            Input::Toggle { on: "on" },
        ),
        // Only in a build with the `pieria` feature, as the releases are.
        #[cfg(feature = "pieria")]
        field(
            crate::probe::pieria::checking::SETTING,
            "Compare Pieria with ffprobe",
            "A trial. Pieria is a media reader that may take over some of FFmpeg's jobs; it comes with Melete's image and isn't used for anything by itself. With this on, each film and episode is read by both, one file at a time and never while a video is converted, and the log says where they differ, naming kinds of media and fields, never files or titles. Melete goes on using ffprobe's answer, and no file is changed. Starts within ten minutes, or at once from Tasks. The first run opens every film and episode, which wakes sleeping disks; after that only what's new or changed.",
            Input::Toggle { on: "on" },
        ),
    ],
};

pub(super) const INTRO_DETECTION: Service = Service {
    key: "intro_detection",
    name: "Intros and credits",
    group: Group::Playback,
    purpose: "Skipping intros and credits",
    about: "Finding intros and credits, so players can offer to skip them: each episode's opening and end are compared with others of its season, and the end of a movie, or of an episode whose credits that didn't find, is looked at alone for a long run of black or silent seconds. Nothing leaves the server.",
    fields: &[field(
        "MELETE_INTRO_DETECTION",
        "Look for intros and credits",
        "The first run reads part of every episode's audio and the end of every movie, which takes a while on a large library.",
        Input::Toggle { on: "on" },
    )],
};

pub(super) const TRANSCODING: Service = Service {
    key: "transcoding",
    name: "Transcoding",
    group: Group::Playback,
    purpose: "How many videos are converted at once",
    about: "When a player can't play a video as it is, Melete converts it while it plays. Each conversion takes a share of the processor (or the graphics card, with MELETE_HWACCEL in .env), so a limit keeps one more from slowing the rest: past it, a conversion nobody has asked anything of for a while gives up its place, and otherwise the player is told Melete is busy. Nothing leaves the server. Melete reads it when it starts, so a change counts from its next start.",
    fields: &[field(
        "MELETE_MAX_TRANSCODES",
        "Conversions at once",
        "1 to 32. When empty: 4, of which at most half as many as the computer has cores are converted on the processor. Used from Melete's next start.",
        Input::Number,
    )],
};

pub(super) const TRICKPLAY: Service = Service {
    key: "trickplay",
    name: "Seek-bar previews",
    group: Group::Playback,
    purpose: "Pictures on the seek bar",
    about: "Small pictures on the seek bar, so you can see where a seek lands: one every 10 seconds of each video, from its keyframes, about 50 to 100 KB a minute of video at 320 pixels wide (5 to 10 MB for a two-hour film), kept in the data folder (trickplay/) and removed when the file changes or goes. Nothing leaves the server.",
    fields: &[
        field(
            "MELETE_TRICKPLAY",
            "Make seek-bar previews",
            "The first run reads every video once, one at a time, which takes a while on a large library.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::trickplay::WIDTH_SETTING,
            "Preview width",
            "Wider pictures look sharper on large screens and take more room. A change makes every preview again in the background, one file at a time; the old ones are shown until then.",
            Input::Choice {
                options: crate::trickplay::WIDTH_CHOICES,
            },
        ),
    ],
};

pub(super) const LOCAL_AI: Service = Service {
    key: "local_ai",
    name: "Local AI",
    group: Group::Library,
    purpose: "AI that runs on this server",
    about: "Melete's own models, run on this server's CPU, so search by description, titles like one and picks need no outside AI. Each model's files go in the data folder (models/), and only the exact files Melete lists are loaded, checked by size and SHA-256. Turned on, search by description, \"Featured for you\", titles like one and mixes from a mood answer here, and the text encoder reads each movie's and series' name, genres, keywords and premise once, in the background, on a few cores and never while a video is transcoded, and keeps a vector of a few KB for each in the database. With a model chosen, it also makes subtitles from the speech of videos that have none, with search by sound on, it reads each track so music can be found by how it sounds, and with translation on, it translates a subtitle when someone asks. Needs Melete's image with the local AI, the release's -ai image (compose.ai.yaml). Nothing leaves the server, unless an admin downloads the models' files from Helicon's releases.",
    fields: &[
        field(
            "MELETE_LOCAL_AI",
            "Run the local AI",
            "The first run reads every title matched on TMDB, a few a second on a small CPU.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::local_ai::download::SETTING,
            "Download models from Helicon's releases",
            "Lets an admin download the models' files from the project's own releases on GitHub, with Download on this page, instead of placing them in models/ by hand. Nothing is downloaded until an admin presses it. Only the request for each file leaves the server: GitHub sees this server's address and which files it asks for, and nothing about the household. Each file must have the listed size and SHA-256 before it's used; one that doesn't is deleted. It can go through the proxy. Off: nothing is downloaded, and files placed by hand still work.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_LOCAL_AI_THREADS",
            "Cores to use",
            "How many of the server's cores the models may use at once. Empty: half of them.",
            Input::Number,
        ),
        field(
            crate::local_ai::search::SEARCH_SETTING,
            "Search by description",
            "Who finds titles from a description. Local AI: the titles nearest it here, once their vectors are made, with nothing sent anywhere. OpenRouter: the model there suggests titles, as set under OpenRouter.",
            Input::Choice {
                options: crate::local_ai::search::SEARCH_CHOICES,
            },
        ),
        field(
            crate::local_ai::taste::PICKS_SETTING,
            "Featured for you and titles like one",
            "Who picks them. Local AI: worked out here from each person's finished and favourite titles and the titles' vectors, with nothing sent anywhere. OpenRouter: the model there picks them, as set under OpenRouter, while AI picks are on.",
            Input::Choice {
                options: crate::local_ai::search::SEARCH_CHOICES,
            },
        ),
        field(
            crate::local_ai::subtitles::SUBTITLES_SETTING,
            "Subtitles where there are none",
            "Makes subtitles in the language spoken for videos with none inside them, beside them or fetched, from their speech, in the background, one video at a time and never while a video is transcoded. Kept in the data folder (subtitles/machine/), never in the library, a few hundred KB each. On eight cores of a desktop CPU, the large model reads speech a little slower than it plays, and the small one about 15 times faster, though often wrong outside English; a small server takes many times longer. The model is loaded only while videos are waiting. Machine-made lines can be wrong. The models' files go in models/ like the others.",
            Input::Choice {
                options: crate::local_ai::subtitles::SUBTITLES_CHOICES,
            },
        ),
        field(
            crate::books::read_along::READ_ALONG_SETTING,
            "Ebooks and audiobooks as one",
            "Listens to each audiobook whose ebook is here too and works out when each sentence is read, so a reader app can switch between reading and listening at the same sentence and follow along. Done once a book, in the background, one book at a time and never while a video is transcoded; the ones someone has started come first, and a book carries on where it stopped. The small model listens to ten hours in about half an hour on four cores of a desktop CPU, and works well for a clear reading in English; the large one takes longer than the book plays, and is for other languages. What's heard is kept in the database, a few MB a book. A recording of another text (abridged, or translated) is told apart and left alone. The models' files go in models/ like the others.",
            Input::Choice {
                options: crate::books::read_along::READ_ALONG_CHOICES,
            },
        ),
        field(
            crate::local_ai::sound::SOUND_SETTING,
            "Search music by its sound",
            "Finds songs by how they sound from a description (\"slow, sad piano\"), shown as \"Sounds like\" beside music asked for by description. The sound encoder reads three ten-second stretches of each song once, in the background, one song at a time and never while a video is transcoded, and keeps a vector of 2 KB for each in the database; about a second a song on eight cores of a desktop CPU. A search reads the description with the description encoder, held for ten minutes after the last search. The sound encoder takes about 280 MB of memory while songs are read, and the description encoder about 500 MB while searches come. The models' files go in models/ like the others.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::local_ai::translating::TRANSLATION_SETTING,
            "Translate subtitles when asked",
            "Lets anyone who may play a video ask for one of its subtitles in another language: French, German, Italian, Japanese or Spanish into English, and English, German, Italian, Japanese or Spanish into French. Translated here, line by line, in the background, one subtitle at a time and never while a video is transcoded; nothing is translated unless someone asks. Kept in the data folder (subtitles/machine/), never in the library, and listed with the video's subtitles as machine-translated. Each pair is a model of about 300 MB in models/, loaded only while a subtitle is waiting for it; a feature-length subtitle takes a few minutes on a desktop CPU. Machine-translated lines can be wrong.",
            Input::Toggle { on: "on" },
        ),
        field(
            crate::local_ai::mix::MIX_SETTING,
            "Mixes from a mood",
            "Who turns a mood into a mix's rules. Local AI: the mix-rules model reads here which of the library's genres fit, and any song length or part of the listening history asked for, with years, and a song length said in so many words, taken from the words; nothing is sent anywhere. It finds no names of artists or albums, and misreads some descriptions. OpenRouter: the model there writes the rules, as set under OpenRouter.",
            Input::Choice {
                options: crate::local_ai::search::SEARCH_CHOICES,
            },
        ),
        field(
            crate::local_ai::on_device::SETTING,
            "Let apps keep models on devices",
            "Lets the apps download the text encoder and the mix-rules model (about 225 MB) from this server and keep them on a phone or computer, so mixes from a mood and music by a sentence still work there with no connection, while those are answered here by the local AI. Only to signed-in devices, at most two files at once per person, each checked by size and SHA-256 before it's sent. Nothing is fetched from outside for it, and no library data goes with them; what someone types on the device stays there. The app deletes them when someone signs out, when this is turned off, or after 90 days unused. Off: devices can't download them, and the apps ask this server as before.",
            Input::Toggle { on: "on" },
        ),
    ],
};

pub(super) const OFFLINE_COPIES: Service = Service {
    key: "offline_copies",
    name: "Offline copies",
    group: Group::Playback,
    purpose: "Copies devices keep to watch offline",
    about: "Converted copies of a film or an episode a device can download and keep, to watch without a connection: made on request in the background, one at a time and only while live conversions leave room, as one MP4 with the subtitles asked for beside it. Kept in the transcode folder (offline/), never in the library: a copy is about as big as its bitrate over its length (some 4.5 GB an hour at 1080p, 2.3 GB at 720p, 1.2 GB at 480p; the size is estimated before it's made), 20 at most per person, and deleted 7 days after its last download, or when the one who asked deletes it. Nothing leaves the server.",
    fields: &[field(
        "MELETE_OFFLINE_COPIES",
        "Let devices ask for offline copies",
        "Copies take room in the transcode folder until they're deleted.",
        Input::Toggle { on: "on" },
    )],
};
