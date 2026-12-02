### Added

- "Skip filler" on the page of a series with filler marks: each viewer's own switch for that
  series, off until they turn it on. While it's on, Next Up, Play and the player's next episode
  and its countdown go to the next episode that isn't filler. Filler episodes stay listed and
  playable, and a season's episodes are tagged "Filler" or "Mixed" whether the switch is on or
  not, with the filler data's credit beside the switch. The switch is read and set with
  `GET` and `PUT /api/v1/me/skip-filler/series/{id}`.
- "Skip filler" for a watch party: its own switch, off until whoever made the party turns it
  on, shown to everyone in it. While it's on, the party's up next and the next episode its
  host's player offers pass over filler; members' own switches play no part in a party. Set
  with `PUT /api/v1/parties/{id}/skip-filler`; a party's answers carry `skip_filler`.
