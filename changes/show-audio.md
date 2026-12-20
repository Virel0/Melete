### Added

- A series or anime page has "Search for upgrades…": choose the show's own audio language
  (or keep its profile's choice, the default) and the lowest quality to accept for it, then
  search for that show's upgrades (`POST /api/v1/wanted/series/{id}/upgrade-search`). The
  chosen language is used over the profile's for the show's releases, RSS and later episodes.
  A file whose audio tracks all name their language and none is the chosen one counts as below
  the cutoff, and a release in that language replaces it when its quality is allowed and its
  resolution is at least the limit: by default one step below the file's (a 2160p file may go
  to 1080p, not 720p), or a resolution chosen for the show. A file whose tracks don't all name
  their language is never replaced for its language. The managed series list gives each
  show's `audio_language` and `lowest_resolution`.
- With English chosen, a dual-audio release counts as having English. Once imported and
  probed, a release whose file proves to lack the chosen language is blocklisted, and the file
  it was to replace is kept.
