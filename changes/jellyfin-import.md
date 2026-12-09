### Added

- `melete import jellyfin <address>`: brings over each person's watched marks, where they
  stopped, and favourite movies and series from a Jellyfin server, a dry run unless `--apply`
  is given. Jellyfin users are mapped to Melete users by hand (`--user`, `--skip-user`), titles
  are found by TMDB id and episodes by their series' TMDB id with season and episode, never by
  name, and what isn't found is listed. Progress Melete already has is never taken back, so it
  can run twice. The API key comes from `--key-file` or `MELETE_IMPORT_JELLYFIN_KEY` and is
  kept nowhere. The README has a "Coming from Jellyfin" section.
