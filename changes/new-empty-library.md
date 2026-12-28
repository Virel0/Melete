### Fixed

- A library whose folder is new and empty can be used. Melete takes an empty folder for a share
  that isn't mounted, so every download into one waited with no end. The Libraries page now has
  "Start using it" beside such a folder, for a library that never had files, and the warning
  says so (`GET /api/v1/libraries/to-start`, `POST /api/v1/libraries/{name}/start`).
