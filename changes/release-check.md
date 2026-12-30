### Fixed

- A book or comic share that has just dropped out no longer makes its library look emptied. A
  file someone adds, a download, or a song from YouTube waits instead of going into the empty
  folder underneath, even when the share goes between two files of one download, and nothing is
  marked as gone. This also covers a library that was started as new while its share wasn't
  mounted.
- **Collected chapters go to the trash** leaves chapters alone when a volume numbers its own
  chapters from 1 again or has no number, as that volume may not be the one that holds them.
- On a small processor, a paused video keeps its place when someone else's conversion couldn't
  have started anyway.
- Streaming a download carries on when other films are grabbed meanwhile, when an admin saves
  another service's settings, and when Deluge moves the finished torrent. A stream started with
  cleanup is still cleaned up after such a save.
- `MELETE_DELUGE_EDGE_START`, `MELETE_DELUGE_PLAYHEAD` and `MELETE_DOWNLOAD_PREVIEWS` set in
  `.env` reach Melete.
- The log no longer says "making seek-bar previews stopped before the end" at each start when
  they are turned off.
