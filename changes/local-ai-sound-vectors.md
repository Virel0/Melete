### Added

- Songs read by how they sound, on the server (Features → Local AI, "Search music by its
  sound", off by default): with the local AI and the setting on, the sound encoder (the audio
  half of LAION CLAP) reads three ten-second stretches of each song once, in the background,
  one song at a time and never while a video is transcoded, and keeps a vector for it. It's
  read again when its file changes. Nothing leaves the server. Searching by these vectors comes
  next.
