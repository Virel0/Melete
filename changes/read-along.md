### Added

- An ebook and its audiobook as one: with the local AI on, "Ebooks and audiobooks as one"
  (Settings, Local AI) listens to each audiobook that has its ebook in the library, once, in the
  background, and works out when each sentence is read. Reader apps can then switch between
  reading and listening at the same sentence, and highlight the words as they're spoken. Off by
  default; nothing leaves the server, and neither file is changed.
- For apps: `GET /api/v1/books/editions/{id}/read-along` says which recordings can be followed, and
  `GET /api/v1/books/editions/{id}/read-along/{audiobook}/{file}` when each sentence of a chapter is read.
