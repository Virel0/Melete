### Fixed

- A stalled or dead torrent that was in Deluge before Melete asked for it is left there with its
  data, instead of being removed when another release takes its place.
- A title removed to make room can be downloaded again when someone asks for it, and an import from
  Radarr or Sonarr no longer starts monitoring it again by itself.
- When the best release is one that failed before with nothing left to bring home, the next best is
  taken instead of none.
- A season pack grabbed while the season was still airing no longer keeps the later episodes from
  being downloaded.
- A release missed because Deluge, an indexer's link or a full download server stopped it is looked
  at again at the next sync, as long as the indexer lists it.
- "Try again" finds a download's files where Deluge has them now, after they were moved there.

### Added

- Health says when Deluge has stopped downloads with an error, such as a full disk.
