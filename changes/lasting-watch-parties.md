### Added

- Watch parties that last, in the API: `GET` and `POST /api/v1/parties`, and `GET`, `PATCH` and
  `DELETE /api/v1/parties/{id}`. A party has a name, who made it, who's been in it, and its own
  history and "next up", kept apart from each member's. Only who made it renames or deletes it.
