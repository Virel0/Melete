### Added

- The reader app keeps each person's place in a book or comic on the server:
  `GET` and `PUT /api/v1/books/editions/{id}/progress` read and write it as a Readium Locator
  (the chapter or page, the progression through it and the whole edition, its title, a few
  words of text, the device and when), and `GET /api/v1/books/progress` lists every place,
  newest first. The newest place wins; a device writing an older one is told the newer.
