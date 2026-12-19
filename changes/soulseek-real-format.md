### Fixed

- A Soulseek download whose track isn't what its name says (an MP3 or FLAC-in-Ogg named
  `.flac`) is checked with ffprobe before anything is imported. When what the track really is
  still meets the music profile and the rest of the album's quality, it's imported named for
  what it is (`02.mp3`, `02.oga`), and the download's message says so; otherwise the download
  isn't put in the library, and its result is blocklisted, as other unsuitable downloads are.
- ffprobe's bit depth is kept with each audio stream (`bit_depth` in a file's media info), so
  a mislabelled 24-bit FLAC counts as FLAC 24bit against the music profile.
- A FLAC or ALAC track named right whose bit depth isn't what its result was taken at (a
  "FLAC 24bit" result that is 16-bit) is checked against the music profile and the rest of the
  album the same way. It keeps its name, and the download is recorded at the quality its
  tracks really are.
