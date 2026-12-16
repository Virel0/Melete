### Added

- Books can be read in the reader app: `GET /api/v1/books/editions/{id}/manifest.json` gives
  an EPUB's manifest in the Readium WebPub shape (its chapters with their words and images),
  `GET /api/v1/books/editions/{id}/chapters/{file}` each chapter as clean blocks (headings,
  paragraphs, images, breaks; a very long chapter is cut and says so), and `GET /api/v1/books/editions/{id}/images/{file}` the book's
  own images as JPEGs sized for the device. The library list now gives each book's words and
  chapters. A scan now reads each EPUB's chapters; books scanned before are read again.
