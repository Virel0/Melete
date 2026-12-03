### Changed

- A way in that opens only `party` (`MELETE_WAYS_IN`), for watch party guests, serves the
  guests' own page at its address and only the files that page loads; the household's page,
  its scripts and every other route answer a bare 404 there, without naming the way. Anyone
  there without an invite that still works, or a party they're in, sees only "This link
  doesn't work. Ask for a new one." The household's ways are unchanged.
- Through such a way, a watch party guest's page loads only its own scripts rather than the
  household's whole page: none of the music player or of the household's own watch party and
  invite code.
