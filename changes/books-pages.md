### Added

- Comics can be read in the reader app: `GET /api/v1/books/editions/{id}/manifest.json` gives
  a comic's pages in the Readium Divina shape (each page's size, spreads, which way it reads,
  chapters), and `GET /api/v1/books/editions/{id}/{file}` its pages (`p000.jpg`…) and cover
  (`cover.jpg`, `cover-large.jpg`, for EPUBs too) as JPEGs sized for the device and cached.
  A scan now reads each page's size from its image's header; comics scanned before are read
  again.
