### Added

- The queue, Wanted songs and an artist's page in Manage say where a song that came in is, by the
  album it's on, with a link to it. An artist's page lists the songs of theirs asked for on their own.

### Fixed

- A song from Soulseek was filed by whatever tags its sharer had left, often a compilation's, so it
  was in the library under a name nobody asked for. A title, artist or album that isn't the song's
  is now corrected when it comes in.
- "In the library" was said of a song as soon as its file was copied, or when its album came in even
  without it. Now it's said once the library's scan has found it; a song missing from its album is
  searched for on its own.
- An album wanted for a song had no release date, so it read "Not out yet" and was never searched
  for again. Its date is now looked up on MusicBrainz, for albums already wanted too.
