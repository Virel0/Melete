### Fixed

- Release names are read more reliably, checked against the names Sonarr and Radarr test their
  own readers with. A season's extras are no longer taken for the whole season, a name holding
  two episodes for one, nor an episode past 9999 for another; anime names with several scripts,
  a season after the year or full-width digits are understood; and an edition written before
  the year no longer becomes part of a film's title.
- A file named "S01E02 - S01E03" or "1x02-1x03" counts as both episodes.
