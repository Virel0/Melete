### Added

- Music by a sentence (`POST /api/v1/ai/music/search`) is answered by the local AI wherever it
  answers mixes from a mood, in the same shape as OpenRouter's filters, with nothing sent and
  no hourly limit. Plain rules in English and French read the genres named, years, favourites,
  an order and an artist named in full; the mix-rules model reads which genres fit otherwise.
  Decades written in words ("the nineties", "les années quatre-vingt") are now read by search
  by description and mixes as well, and "rap", "électro" and "classique" name Hip-Hop,
  Electronic and Classical.
