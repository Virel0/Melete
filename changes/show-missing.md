### Added

- A series or anime page has its own "Search all missing" (`POST
  /api/v1/wanted/series/{id}/missing-search`), for that show alone: the series area's one run,
  paced as the area's, and followed and stopped as it is.

### Changed

- "Search all missing" for series looks for a pack of the whole show first (the complete series,
  or a batch numbering every episode TMDB lists) when at least half of a show's monitored
  episodes are missing, from two seasons or more. It uses the first missing season's search, so
  no indexer is asked more often; when there's no such pack, that season's own packs are tried
  from the same search, then the other seasons and single episodes, as before.
