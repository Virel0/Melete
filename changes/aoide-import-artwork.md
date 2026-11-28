### Added

- `melete import aoide --jellyfin <address>` fetches each playlist's chosen Jellyfin artwork
  from the old server while it still runs, and keeps it as the playlist's own image. The API key
  is read from `--jellyfin-key-file <path>` or `MELETE_IMPORT_JELLYFIN_KEY`, never the command
  line. Artwork that can't be had stays cleared, counted in the report by reason. Without
  `--jellyfin`, nothing is fetched and the artwork is cleared as before.
