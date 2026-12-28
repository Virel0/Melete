### Added

- Moods in the web reader, for admins: choose what each chapter of a book or comic feels like
  (calm, warm, joyful, sad, tense, dark, eerie or grand) and how strongly, for reader apps to set
  their light and sound by.
- A book can bring its own: `Dune.epub.moods.json` beside `Dune.epub` is read, never written.
- `GET /api/v1/books/editions/{id}/moods` and `PUT /api/v1/manage/books/editions/{id}/moods`.
