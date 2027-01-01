### Added

- One search for everything. The search bar (a click, Ctrl+K or /) and the Search page find films,
  shows, people, music, books and comics, collections, playlists, Melete's own pages and, for
  admins, every setting by its name, with what fits best first whichever it is.
- The Search page also finds what isn't in the library, to ask for: films and shows, and now music,
  books and manga. It looks by itself while discovery is on, else when asked to.
- `GET /api/v1/people`: finding people by name among the titles in the library.
- `sort=match` on the lists of movies, series, artists, albums and tracks: what fits `q` closest
  first, so a short list holds the film called "Up" before those with "up" in their names.

### Changed

- The search button in the header is a bar where there's room for one.
