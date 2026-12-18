### Added

- Wanted books, audiobooks and comics are searched for on the indexers in their own categories
  (ebooks 7000 and 7020, comics 7030, audiobooks 3030; The Pirate Bay's books, comics and
  audiobooks and Nyaa's translated literature are mapped to those), and an approved book
  request is searched for at once with its best result grabbed. Admins can search for a wanted
  book or comic and see every result with its reasons (`POST /api/v1/wanted/books/{id}/search`,
  `POST /api/v1/wanted/comics/{id}/search`). Book and comic downloads wait on the download
  server until books are imported.
