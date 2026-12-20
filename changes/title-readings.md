### Added

- Music titles' readings in Latin letters (Settings → Title readings, beside Lyrics
  pronunciation, `MELETE_TITLE_READINGS`, off by default): track titles and artists, album
  titles and artists, and artists' names in Japanese, Korean or Cyrillic come with their
  reading, romanised as lyrics are (青のすみか as "Ao no Sumika"), in `title_reading`,
  `artist_reading`, `album_reading` and `name_reading`. Kanji are read as Japanese when the
  text or the text beside it has kana, such as a kanji-only title by an artist whose name has
  kana. Worked out on the server after each scan, and for the whole library when turned on;
  nothing leaves the server.
- Music titles in English (Settings → Title translation, `MELETE_TITLE_TRANSLATION`, off by
  default, and only with LibreTranslate set up): the same text in a script other than
  Latin translated through the household's LibreTranslate in the background, one text a
  second, each once, in `title_english`, `artist_english`, `album_english` and `name_english`.
  A failed one is tried again an hour later, then later after each failure; a changed title is
  translated afresh. Latin text is never sent.
- Music search (`q` on tracks, albums and artists, and `q_in=track`) also finds titles and
  names by their reading and English, case, spaces, hyphens and accents aside: "aonosumika"
  and "ao no sumika" both find 青のすみか.
