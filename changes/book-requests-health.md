### Added

- Admin health has a Books area: book, audiobook, comic and manga requests waiting for a
  decision are counted there, as each other kind is under its own area. The Books service in
  Manage shows them, and `GET /api/v1/admin/health` gains the `books` area, last. The Requests
  area's total still counts only the kinds apps list there.
