### Changed

- When a watch-only seek hits a missing piece, Melete can check whether
  the piece is still pending before reopening the video. This can save
  two reloads. A piece arriving just after a check can take longer to play.
