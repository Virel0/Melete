### Changed

- A show that's mostly missing is taken as one big pack even when no pack holds every season: of
  the packs found, the best of those holding the most missing episodes, when that's at least half
  of them. A batch of a long show still airing no longer loses to a smaller pack and a pile of
  single episodes. An approved request for a whole show looks for such a pack first too, where it
  went season by season.
- An indexer left alone because it gets too many requests (429) isn't shown as failed: the pages
  say it's left alone and for how long. One with nothing of the kind searched for is shown as not
  asked.

### Fixed

- A batch numbered from the first episode that doesn't fit a search says what it holds and why it
  doesn't fit ("seasons 1–20, and it doesn't hold season 21"), where it said TMDB's list was
  needed even when that had been read.
