//! Music titles in another script: their readings in Latin letters, worked out on the server,
//! and their English, through the LibreTranslate set up for lyrics.

use super::*;

pub(super) const TITLE_READINGS: Service = Service {
    key: "title_readings",
    name: "Title readings",
    group: Group::Lyrics,
    purpose: "Music titles' readings in Latin letters",
    about: "Track and album titles, artists and artists' names in Japanese, Korean or Cyrillic shown with their reading in Latin letters (青のすみか as Ao no Sumika), and found by it in music searches, typed with or without spaces. Worked out on the server after each scan, and for the whole library when turned on; nothing leaves it. Turned off, the readings are cleared.",
    fields: &[field(
        "MELETE_TITLE_READINGS",
        "Show titles' readings",
        "Japanese in Hepburn (kanji read as Japanese when the title, its artist or its album has kana), Korean in the Revised Romanization, Cyrillic letter by letter, as for lyrics.",
        Input::Toggle { on: "on" },
    )],
};

pub(super) const TITLE_TRANSLATION: Service = Service {
    key: "title_translation",
    name: "Title translation (LibreTranslate)",
    group: Group::Lyrics,
    purpose: "Music titles in English",
    about: "Track and album titles, artists and artists' names in a script other than Latin shown with their English, and found by it in music searches. Each such title or name leaves the server once, on its own, to the LibreTranslate set up under Lyrics translation and nowhere else, in the background, one a second; one that fails is tried again later. Latin text is never sent. Turned off, the English is cleared from what the apps see; what LibreTranslate answered is kept on the server for when it's turned on again.",
    fields: &[field(
        "MELETE_TITLE_TRANSLATION",
        "Translate titles into English",
        "Needs LibreTranslate's address under Lyrics translation. A large library takes a while the first time.",
        Input::Toggle { on: "on" },
    )],
};
