### Changed

- Request lists and streams (`GET /api/v1/requests`, `/api/v1/requests/events`, the `requests`
  event of `/api/v1/events`) take the kinds to give (`kinds`, `request_kinds`); left out, they
  give movies, series and music only, as before, so apps that don't know book requests never
  meet one. Book, audiobook and comic requests answer with what only they have (author,
  language, a comic's volumes, a manga's colour).
