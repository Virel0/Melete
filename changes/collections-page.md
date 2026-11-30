### Added

- A Collections page under Watch, after My List. It shows each collection the library has a film
  from, by name, as a poster card with how many of its films are in the library. The poster is
  the collection's own, else its earliest film's. A card opens the collection's page, as a
  film's "Part of …" link does. Only collections with a film you may see are listed, and the
  count is of those films. `GET /api/v1/collections` lists them; nothing is asked of TMDB.
