### Added

- Audiobooks libraries (`MELETE_LIBRARY_<NAME>=audiobooks:<path>`): each M4B, and each folder
  of audio files (MP3, M4A, Ogg, Opus, FLAC; disc folders included), is an audiobook, with its
  length, chapters, authors and narrators read by ffprobe. An audiobook and its ebook are one
  work when the author and title match, and each one's manifest links the other. Parts are
  served as they are, with ranges, or through stream links like music's, and listening places
  are kept like reading places. Audiobooks aren't listed for the reader app until it plays them.
