### Fixed

- After an interruption, watching ten seconds across several short seeks
  restores the shorter initial retry delay for a watch-only stream.
  Skipping ahead does not count as watching.
