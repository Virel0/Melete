### Fixed

- A music file whose content isn't what its name says is no longer read or tagged on a guess.
  The tag reader took some FLAC-in-Ogg files named `.flac` for MP3 or AAC, read nonsense from
  them and, when an album was fixed at import, wrote an MP3's tag into them. Now a kind the
  reader only guessed at counts only when the name says the same and the file doesn't start as
  another container does; otherwise ffprobe says what the file is, as for formats the reader
  doesn't know. An album fix tags each track only as the kind ffprobe finds it to be, and its
  note says what a file is when that isn't what its name says: "couldn't tag 02.flac (it's Ogg
  FLAC, not FLAC)".
