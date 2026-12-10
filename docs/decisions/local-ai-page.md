Decision: The Local AI page under Features shows, below its settings, what `GET /api/v1/admin/local-ai` reports: whether the build has the local AI, on or off, the cores it may use, how many titles matched on TMDB have their vectors and why the rest wait, and each model with its licence, its source and every file's state, size and SHA-256. A "Check again" button asks afresh.

Why: Until the project publishes the models, an admin places the files by hand, so the page has to say which files, with which names, and what's wrong with one that's there but isn't loaded. Showing the exact size and checksum lets them check a download before copying it. The title count tells them the first reading is still going rather than stuck.

Date: 2026-12-10
