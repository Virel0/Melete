### Added

- A simple reader in the web UI: Books under Watch (once there's anything to read) shows your
  books and comics with your place in each, and opens them in a reader: comics, manga (right
  to left when the comic says so) and PDFs a page at a time, books a chapter at a time. Your
  place is kept as the reader app keeps it, and when another device has a newer one, the
  reader offers to go there.
- `GET /api/v1/books/library?limit=N` returns only the first N editions, so an app can ask
  whether there's anything to read without loading the whole library.
