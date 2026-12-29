### Fixed

- A watch-only video can keep playing when a missing piece arrives a moment late.
  Melete waits once during direct playback and checks the piece again before
  sending any of its bytes. This also works for pieces up to 8 MiB once the
  stream has delivered at least one piece’s worth of continuous video.
