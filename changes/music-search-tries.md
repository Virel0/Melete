### Changed

- Searching for music to ask for finds a song or album when its artist is typed with it, such as
  "orbiter noah kahan", and puts what was typed whole first.

### Fixed

- Searching for music, and asking for what was found, no longer fails as soon as MusicBrainz is
  busy: it's tried for up to half a minute, goes ahead of background matching, and a search made
  before gets its last answer when MusicBrainz is slow.
- An artist search no longer waits more than three seconds for artists' portraits.
