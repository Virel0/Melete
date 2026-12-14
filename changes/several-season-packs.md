### Fixed

- A pack named for several seasons with a plus ("S01+02", "S01+S02", "S1+S2+S3", "Season
  1+2") is read as all of them, not as its first season alone. Taken for one season, it brought
  every file into that season's folder, and failed when two seasons each had an episode 01.
- In a pack, a season's folder ("Season 2", "Show S02", "[Group] Show S2 [BD]") says which
  season its files are. "Season 2/Show - 01.mkv" was read as the series' first episode, so
  season 2's episode could come home as season 1's. Each season's folder is read by exact fit:
  numbered from the season's own first episode, or from the series' first, whichever its
  numbers fit; when they fit both as different episodes, or neither, the folder stays behind
  and the download says why. When nothing tells two seasons numbered alike apart, neither
  comes home.
