### Fixed

- An imported track the tag reader can't open, such as FLAC in an Ogg container under a
  `.flac` name, is still measured: ffprobe gives its length and ffmpeg its loudness, so the
  album's ReplayGain is worked out from every track instead of being left off. When such a
  track can't be tagged, the download's note says what the file really is ("couldn't tag
  16. Song.flac (it's Ogg FLAC, not FLAC)").
