### Added

- The groundwork for Melete's own AI, run on the server (`docs/LOCAL-AI.md`, step 1): a build
  with the `local-ai` feature runs the project's text encoder from Helicon, reading its files
  only from the data folder's `models/` folder and only when each has exactly the size and
  SHA-256 Melete lists. With Local AI turned on (Settings, Features; off by default), every
  movie and series matched on TMDB gets a vector from its name, genres, keywords and premise,
  in the background, on half the server's cores by default and never while a video is
  transcoded; a changed premise or a new model makes it again. `GET /api/v1/admin/local-ai`
  shows each model's files and how many titles have a vector. Search, titles like one and
  picks use them next. Nothing leaves the server.

### Changed

- serde 1.0.230, as 1.0.229 was yanked.
