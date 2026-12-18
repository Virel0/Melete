### Added

- Finding books and audiobooks to request on Open Library (off by default; Outside services,
  Open Library). The ask form's "Find it on Open Library" lists works by the title and author
  typed, marked in your library, wanted or asked for by you; asking for one takes its title,
  author and editions' ISBNs from Open Library (`GET /api/v1/requests/search/books`,
  `ol_work_id` on `POST /api/v1/requests/books`). Wanted books keep those ISBNs, and a book
  is in the library when an edition has one of them.
