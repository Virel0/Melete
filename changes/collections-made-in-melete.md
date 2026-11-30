### Added

- Collections that admins put together. A collection made in Melete has a name and holds films
  and series, for a group TMDB doesn't make. A series can join TMDB's collection of films, so a
  series and the films made from it share one collection. Collections list films and series
  together in release order, a series by its first air date. A title's credits list every
  collection it's in (`collections`), so a series' page can link to its collection as a film's
  does. Taking a title out, or deleting a collection, never removes it from the library. The
  API is `/api/v1/collections/made` and `/api/v1/collections/{id}/titles`, for admins; the
  pages and the controls in Manage follow.
