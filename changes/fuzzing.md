### Security

- What reads files and answers from strangers (torrents, release names, indexers' answers,
  subtitles, lyrics, comics, books, playlists) is now fuzzed: fed changed inputs on every change,
  and for longer each week. See `docs/FUZZING.md`.

### Fixed

- A playlist file with a track length that can't be one (`0:6309187226082275157`, `3:-5`) no longer
  gives the track a nonsense length. Fuzzing found it.
