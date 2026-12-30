### Fixed

- A watch-only stream can keep playing through up to three consecutive
  late pieces in the same response. Melete waits up to three seconds in
  all and verifies each piece before sending any of its bytes. A larger
  piece up to 8 MiB can qualify after at least that much continuous video.
