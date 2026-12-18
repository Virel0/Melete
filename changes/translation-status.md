### Added

- `GET /api/v1/files/{id}/subtitles/translations`: a file's subtitle translations as they
  stand (`waiting` with lines done out of the total, `made` with its track, or `failed` with
  why), without asking for or starting any.
- The event stream sends `translations`: the translations the user asked for that are waiting,
  with their progress, and once more when each is made or fails, so an app knows when to read
  the subtitle list again.
