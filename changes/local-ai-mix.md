### Added

- Mixes from a mood from the local AI: with it on and the mix-rules model's files in the models
  folder, Helicon's mix-rules model reads which of the library's genres fit a description, and
  any song length or part of the listening history it asks for (favourites, rarely played, not
  heard lately, never played); years, and a song length said in so many words, come from the
  words ("80s", "since 2010", "nothing over 5 minutes"). The answer is the same smart-playlist
  rules OpenRouter's mix gives, with no names, and nothing is sent anywhere; when nothing could
  be read as a rule, there are no rules and the answer says why. The model misreads some
  descriptions, so an admin can hand mixes back to OpenRouter (Local AI, Mixes from a mood).
  The apps need no change.

### Fixed

- Search by description reads "nothing over", "not over" and "no longer than" a running time
  as at most, not at least.
