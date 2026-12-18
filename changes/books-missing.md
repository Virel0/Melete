### Added

- RSS syncs look out for wanted books, audiobooks and comics. When any are wanted, each
  indexer is also asked for its newest releases in the categories of the kinds wanted. A new
  release that names a wanted book (its author and title) or comic (its series) of its kind is
  decided on with the book release rules, and the best one is grabbed when nothing is on its
  way.
- "Search all missing" for books, on the Wanted books and Wanted comics pages: every
  monitored wanted book or audiobook no library has, and every comic with a wanted volume no
  comics library has, searched for one at a time (`"area": "books"` on
  `POST /api/v1/missing-searches`).
- A comic that follows new volumes wants them as MangaUpdates lists them. Its MangaUpdates
  page is read again once a week at most, before an RSS sync or a run, when MangaUpdates is
  on. A comic that doesn't follow new volumes wants only those its series had when it was
  asked for.
- RSS sync searches name the wanted book or comic they were for (`wanted_book_id`,
  `wanted_comic_id`).
