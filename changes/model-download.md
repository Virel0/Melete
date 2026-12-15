### Added

- Download the local AI's models from Helicon's releases (Settings → Features → Local AI, off
  by default): with it on, an admin can download one model's files, or those the features
  turned on need (`POST /api/v1/admin/local-ai/models/{id}/download`,
  `POST /api/v1/admin/local-ai/download`), and `GET /api/v1/admin/local-ai` shows how the
  downloads stand. Files come from the one Helicon release this version names, one at a time,
  resumed after an interruption, and are used only once their size and SHA-256 are the listed
  ones; one that isn't is deleted. Nothing downloads until an admin asks. GitHub sees the
  server's address and which files it asks for; it can go through the proxy. Files placed by
  hand still work, on or off.
