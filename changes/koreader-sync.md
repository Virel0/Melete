### Added

- KOReader's progress sync at `/api/v1/koreader` (set it as KOReader's custom sync server, and
  sign in with a reading key). KOReader's place in each book is kept for the person's other
  KOReader devices; in a comic's CBZ or a PDF, the page also becomes their place in the reader
  app, and a newer place there is sent back to KOReader. A place in an EPUB stays KOReader's
  own, as its position in the text doesn't match the reader app's.
