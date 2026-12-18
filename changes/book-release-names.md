### Added

- Book, audiobook and comic release names are read and judged against what's wanted: format,
  language, a comic's volumes, chapters, abridged audiobooks and colour. MOBI and AZW3 are never
  taken; chapters aren't either. A manga wanted in colour takes only coloured releases unless
  black and white is allowed as a fallback, and one wanted in black and white never takes a
  coloured one. Admins rank the formats each kind takes
  (`/api/v1/requests/settings/book-releases`) and can see why a release name would or wouldn't
  be taken for a wanted book or comic (`GET /api/v1/wanted/books/{id}/release`,
  `GET /api/v1/wanted/comics/{id}/release`).
