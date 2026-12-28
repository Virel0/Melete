### Added

- Requests for books, audiobooks and comics show how they're getting on, as films and music do:
  looking, downloading, copying home and in the library. While one is looked for, it says how
  the last search went, such as nothing found, nothing that fits, or no indexer with comics
  categories. A series says how many volumes are here (`GET /api/v1/progress/books/{id}` and
  `/progress/comics/{id}`, and `progress` on the requests).
- Search, and Search and choose, for each wanted book and comic.
- More pages for Books in Manage: its queue, replaced files, what each indexer is asked for,
  how downloads arrive, and Formats, where the formats taken are put in order.
- `wanted_book_id` and `wanted_comic_id` on a download, and `books` for clearing failed ones.

### Fixed

- A stalled or dead torrent for a book or comic is replaced by another release, as a film's is.
- Books' downloads show under their own title in the list of what's on the move, and a failed
  one stops counting once another brought the book.
