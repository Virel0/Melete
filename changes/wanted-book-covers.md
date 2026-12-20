### Added

- Wanted books show their cover from Open Library, when they were asked for by an Open
  Library work that has one. The cover is fetched once by its cover id while Open Library is
  on, kept on the server, and still shown after Open Library is turned off
  (`GET /api/v1/wanted/books/{id}/cover`; `cover` on `GET /api/v1/wanted/books`).
