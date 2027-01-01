### Added

- Pieria, a media reader that may take over some of FFmpeg's jobs, comes with Melete's images,
  switched off. "Compare Pieria with ffprobe" (Features, Library scans) reads each film and episode
  with both, one at a time in the background, and the log says where their answers differ, without naming a
  file or title. ffprobe's answer stays the one used, and nothing leaves the server
  (`MELETE_PIERIA_CHECK`, off by default; [`docs/PIERIA.md`](docs/PIERIA.md)).
