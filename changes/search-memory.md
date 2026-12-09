### Added

- Search memory (Settings → AI features, on by default): after a search by description, what
  each person opens and watches moves up a few places the next time they search the same
  words, and a title they gave up on within three minutes moves down. It's each person's own,
  kept on the server for a year (a search nothing was opened from, for a day) and never sent
  anywhere; anyone can clear theirs on their Account page, and turning it off forgets it all.
  Searches by description return a `search` id, and apps say which result was opened with
  `POST /api/v1/ai/search/{id}/opened`; plays are read from the progress apps already report.
