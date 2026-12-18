### Added

- Finding manga series to request on MangaUpdates (off by default; Outside services,
  MangaUpdates). The ask form's "Find it on MangaUpdates" lists series by the title typed, with
  how many of their volumes are in your library; asking for one takes its title from
  MangaUpdates, follows new volumes only while the series isn't complete, and asks for a
  coloured edition listed as its own series when the request is for colour
  (`GET /api/v1/requests/search/manga`, `mu_series_id` on `POST /api/v1/requests/books`).
  Wanted comics show MangaUpdates' volume count and whether the series is complete.
